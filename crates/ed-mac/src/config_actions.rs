//! 設定・キーバインドの読み込みと反映、⌘, で開く。ファイルの読み書きは I/O スレッド（`config_io`）。

use crossbeam_channel::{TryRecvError, unbounded};
use dispatch2::DispatchQueue;
use objc2::{DefinedClass, MainThreadOnly};
use objc2_app_kit::NSApplication;

use crate::config_files::{self, ConfigKind};
use crate::config_io::ConfigLoad;
use crate::dialogs;
use crate::editor_actions::with_view;
use crate::editor_view::EditorView;
use crate::io_worker::IoRequest;
use crate::keymap::{self, Keymap};
use crate::menu;

impl EditorView {
    /// 利用者の設定（またはキーバインド）を I/O スレッドで読む。届いたら `receive_config` で当てはめる。
    pub(crate) fn load_config(&self, kind: ConfigKind) {
        let (reply, receiver) = unbounded();
        self.ivars().config_replies.borrow_mut().push(receiver);
        self.io().send(IoRequest::LoadConfig { kind, reply });
    }

    /// 届いている設定を当てはめる（起動時は最初のフレームの前にも呼ぶ）。
    pub(crate) fn receive_config(&self) {
        let mut loads = Vec::new();
        self.ivars().config_replies.borrow_mut().retain(|receiver| match receiver.try_recv() {
            Ok(load) => {
                loads.push(load);
                false
            }
            Err(TryRecvError::Empty) => true,
            Err(TryRecvError::Disconnected) => false,
        });
        for load in loads {
            self.apply_config(load);
        }
    }

    /// 起動時、利用者のキーバインドがまだ届いていなければ既定の割り当てをメニューに付ける。
    pub(crate) fn ensure_keymap(&self) {
        if self.ivars().keymap.borrow().bindings().is_empty() {
            self.set_keymap(keymap::defaults());
        }
    }

    fn set_keymap(&self, keymap: Keymap) {
        if let Some(main_menu) = NSApplication::sharedApplication(self.mtm()).mainMenu() {
            menu::apply_keymap(&main_menu, &keymap);
        }
        *self.ivars().keymap.borrow_mut() = keymap;
        self.ivars().pending_keys.borrow_mut().clear();
    }

    fn apply_config(&self, load: ConfigLoad) {
        let (file, problems) = match load {
            ConfigLoad::Settings(loaded) => {
                let face = loaded.settings.font_face.clone();
                let found = self.ivars().state.borrow_mut().apply_settings(loaded.settings);
                let mut problems = loaded.problems;
                if !found {
                    problems.push(format!("フォント「{face}」が見つからないので、システムの等幅フォントを使います"));
                }
                self.sync_geometry_after_font_change();
                (config_files::USER_SETTINGS_FILE, problems)
            }
            ConfigLoad::Keymap(loaded) => {
                self.set_keymap(loaded.keymap);
                (config_files::USER_KEYMAP_FILE, loaded.problems)
            }
        };
        if !problems.is_empty() {
            // 起動時はランループが回ってから知らせる（最初のフレームを待たせない）。
            let detail = problems.join("\n");
            DispatchQueue::main().exec_async(move || {
                with_view(|view| dialogs::show_error(view.mtm(), &format!("{file} に誤りがあります"), &detail));
            });
        }
    }

    /// フォントが変わると行の高さが変わるので、パネル・パレットの位置とカーソルの見え方を直して描き直す。
    fn sync_geometry_after_font_change(&self) {
        self.place_find_bar();
        self.place_palette();
        self.after_change(false);
    }

    /// ⌘,（設定）・キーバインド: 既定のファイルを書き出してから、既定と利用者のファイルをタブで開く。
    pub(crate) fn open_config(&self, kind: ConfigKind) {
        self.io().send(IoRequest::PrepareConfig { kind });
    }

    pub(crate) fn open_config_files(&self, result: Result<(std::path::PathBuf, std::path::PathBuf), String>) {
        match result {
            Ok((defaults, user)) => self.open_paths(vec![defaults, user]),
            Err(error) => dialogs::show_error(self.mtm(), "設定ファイルを用意できませんでした", &error),
        }
    }
}
