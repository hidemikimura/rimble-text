//! 「アップデートを確認…」と起動後の自動確認。判断は `update_check`、通信は `update_net`。
//!
//! 起動時の確認は最初のフレームから十分後に1回だけ（設定 `check_for_updates`）。見つかったら尋ね、
//! 了承されたら zip を取って確かめ・展開し、終了後に入れ替えて起動し直すスクリプトを動かしてから終了する。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use dispatch2::{DispatchQueue, DispatchTime};
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSBundle, NSString};

use crate::dialogs;
use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::update_check::{self, CheckResult, UpdateConfig};
use crate::update_net;

/// 起動してから自動で確認するまでの時間（起動直後の処理と重ねない）。
const STARTUP_CHECK_DELAY: Duration = Duration::from_secs(10);

/// 確認・ダウンロードの最中（重ねて始めない）。
static BUSY: AtomicBool = AtomicBool::new(false);

impl EditorView {
    /// 起動後しばらくしてから、設定で許されていれば確認する。
    pub fn schedule_update_check(&self) {
        let when = DispatchTime::try_from(STARTUP_CHECK_DELAY).unwrap_or(DispatchTime::NOW);
        let _ = DispatchQueue::main().after(when, || {
            with_view(|view| {
                if view.ivars().state.borrow().settings.check_for_updates {
                    view.check_for_updates(false);
                }
            });
        });
    }

    /// 更新を確かめる。`manual`（メニューから）なら、最新の時や確かめられない時も知らせる。
    pub(crate) fn check_for_updates(&self, manual: bool) {
        let config = match current_config() {
            Ok(config) => config,
            Err(reason) => {
                if manual {
                    dialogs::show_error(self.mtm(), "アップデートを確認できません", &reason);
                }
                return;
            }
        };
        if BUSY.swap(true, Ordering::AcqRel) {
            if manual {
                dialogs::alert(
                    self.mtm(),
                    "アップデートを確認しています",
                    "終わるまでお待ちください。",
                    &["OK"],
                    false,
                );
            }
            return;
        }
        let feed = config.feed.clone();
        update_net::fetch(
            &feed,
            Box::new(move |result| {
                let outcome = result.and_then(|json| update_check::evaluate(&json, &config).map_err(|e| e.to_string()));
                DispatchQueue::main().exec_async(move || {
                    with_view(|view| view.finish_check(outcome, &config, manual));
                });
            }),
        );
    }

    fn finish_check(&self, outcome: Result<CheckResult, String>, config: &UpdateConfig, manual: bool) {
        #[cfg(debug_assertions)]
        eprintln!("[debug] update check: {outcome:?}");
        let manifest = match outcome {
            Ok(CheckResult::Available(manifest)) => manifest,
            Ok(CheckResult::UpToDate) => {
                BUSY.store(false, Ordering::Release);
                if manual {
                    let detail = format!("Rimble Text {} は最新の版です。", config.current);
                    dialogs::alert(self.mtm(), "最新の版です", &detail, &["OK"], false);
                }
                return;
            }
            Err(error) => {
                BUSY.store(false, Ordering::Release);
                if manual {
                    dialogs::show_error(self.mtm(), "アップデートを確認できませんでした", &error);
                } else {
                    eprintln!("rimble-text: update check failed: {error}");
                }
                return;
            }
        };
        let message = format!("Rimble Text {} が出ています", manifest.version);
        let mut detail = format!("今の版は {} です。ダウンロードして入れ替え、再起動しますか？", config.current);
        if !manifest.notes.is_empty() {
            detail.push_str("\n\n");
            detail.push_str(&manifest.notes);
        }
        let buttons = ["ダウンロードして再起動", "あとで"];
        if dialogs::alert(self.mtm(), &message, &detail, &buttons, false) != 0 {
            BUSY.store(false, Ordering::Release);
            return;
        }
        let work = std::env::temp_dir().join(format!("rimble-update-{}", std::process::id()));
        let app = config.app.clone();
        update_net::download(
            &manifest.url.clone(),
            work.join("update.zip"),
            Box::new(move |result| {
                // 確かめ・展開・スクリプトの起動はここ（裏のキュー）で行う。
                let prepared = result.and_then(|zip| install(&zip, &manifest, &work, &app));
                DispatchQueue::main().exec_async(move || with_view(|view| view.finish_download(prepared)));
            }),
        );
    }

    /// 入れ替えのスクリプトが待っているので、終了する（未保存の編集はセッションに残る）。
    fn finish_download(&self, prepared: Result<(), String>) {
        BUSY.store(false, Ordering::Release);
        match prepared {
            Ok(()) => NSApplication::sharedApplication(self.mtm()).terminate(None),
            Err(error) => dialogs::show_error(self.mtm(), "アップデートできませんでした", &error),
        }
    }
}

/// zip を確かめて展開し、終了を待って入れ替えるスクリプトを動かす。
fn install(zip: &Path, manifest: &ed_update::Manifest, work: &Path, app: &Path) -> Result<(), String> {
    if !update_check::can_replace(app) {
        let folder = app.parent().map_or_else(String::new, |p| p.display().to_string());
        return Err(format!("{folder} に書き込めないので入れ替えられません。DMG から入れ直してください。"));
    }
    let new_app = update_check::unpack(zip, manifest, work)?;
    let script: PathBuf = work.join("install.sh");
    std::fs::write(&script, update_check::install_script(app, &new_app, std::process::id()))
        .map_err(|e| format!("{}: {e}", script.display()))?;
    std::process::Command::new("/bin/sh")
        .arg(&script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("入れ替えを始められませんでした: {e}"))
}

/// このアプリの Info.plist とバンドルの場所から。
fn current_config() -> Result<UpdateConfig, String> {
    let bundle = NSBundle::mainBundle();
    let info = |key: &str| {
        let value = bundle.objectForInfoDictionaryKey(&NSString::from_str(key))?;
        value.downcast_ref::<NSString>().map(NSString::to_string)
    };
    update_check::config_from(info, Path::new(&bundle.bundlePath().to_string()))
}
