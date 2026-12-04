//! 自動更新のネットワーク（NSURLSession）。キャッシュもクッキーも持たない ephemeral のセッションを使う。
//!
//! 完了の処理は NSURLSession の裏のキューで呼ばれる（メインスレッドではない）。重い処理（SHA-256・展開）は
//! そのまま裏で行い、結果だけをメインキューへ戻すのは呼び出し側の役目。

use std::path::PathBuf;
use std::sync::Mutex;

use block2::RcBlock;
use objc2_foundation::{
    NSData, NSError, NSHTTPURLResponse, NSString, NSURL, NSURLResponse, NSURLSession, NSURLSessionConfiguration,
};

/// 取った内容（または誤りの説明）を受け取る。1回だけ呼ばれる。
type Done<T> = Box<dyn FnOnce(Result<T, String>) + Send>;

/// `url` の内容を取る（latest.json）。
pub fn fetch(url: &str, done: Done<Vec<u8>>) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        done(Err(format!("URL が正しくありません: {url}")));
        return;
    };
    let slot = Mutex::new(Some(done));
    let block = RcBlock::new(move |data: *mut NSData, response: *mut NSURLResponse, error: *mut NSError| {
        let Some(done) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
        // SAFETY: NSURLSession が渡すポインタは null か、この呼び出しの間は有効なオブジェクト。
        let (data, response, error) = unsafe { (data.as_ref(), response.as_ref(), error.as_ref()) };
        done(check(response, error).and_then(|()| data.map(NSData::to_vec).ok_or_else(|| "応答が空です".to_owned())));
    });
    let session = session();
    // SAFETY: URL とブロックは有効。ブロックは NSURLSession が保持する。
    let task = unsafe { session.dataTaskWithURL_completionHandler(&url, &block) };
    task.resume();
    session.finishTasksAndInvalidate();
}

/// `url` を `dest` へダウンロードする（zip）。
pub fn download(url: &str, dest: PathBuf, done: Done<PathBuf>) {
    let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) else {
        done(Err(format!("URL が正しくありません: {url}")));
        return;
    };
    let slot = Mutex::new(Some(done));
    let block = RcBlock::new(move |location: *mut NSURL, response: *mut NSURLResponse, error: *mut NSError| {
        let Some(done) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
        // SAFETY: NSURLSession が渡すポインタは null か、この呼び出しの間は有効なオブジェクト。
        let (location, response, error) = unsafe { (location.as_ref(), response.as_ref(), error.as_ref()) };
        // 一時ファイルはこの呼び出しから戻ると消されるので、ここで移す。
        let moved = check(response, error).and_then(|()| {
            let source = location.and_then(NSURL::path).ok_or("ダウンロードしたファイルがありません")?;
            let source = PathBuf::from(source.to_string());
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
            }
            std::fs::rename(&source, &dest)
                .or_else(|_| std::fs::copy(&source, &dest).map(|_| ()))
                .map_err(|e| format!("{}: {e}", dest.display()))?;
            Ok(dest.clone())
        });
        done(moved);
    });
    let session = session();
    // SAFETY: URL とブロックは有効。ブロックは NSURLSession が保持する。
    let task = unsafe { session.downloadTaskWithURL_completionHandler(&url, &block) };
    task.resume();
    session.finishTasksAndInvalidate();
}

/// 依頼ごとのセッション。依頼を出したら `finishTasksAndInvalidate` で、終わり次第手放す。
fn session() -> objc2::rc::Retained<NSURLSession> {
    NSURLSession::sessionWithConfiguration(&NSURLSessionConfiguration::ephemeralSessionConfiguration())
}

/// 通信の誤りと、HTTP の状態（200 番台以外は誤り）。
fn check(response: Option<&NSURLResponse>, error: Option<&NSError>) -> Result<(), String> {
    if let Some(error) = error {
        return Err(error.localizedDescription().to_string());
    }
    let status = response.and_then(|r| r.downcast_ref::<NSHTTPURLResponse>()).map(NSHTTPURLResponse::statusCode);
    match status {
        Some(200..=299) => Ok(()),
        Some(code) => Err(format!("サーバーが {code} を返しました")),
        None => Err("サーバーから応答がありません".to_owned()),
    }
}
