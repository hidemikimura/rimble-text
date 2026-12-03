//! Rimble Text 本体。起動シーケンスは docs/DESIGN.md 9章。

fn main() {
    // 計測の起点。これより前に重い処理を置かないこと。
    let startup = ed_mac::StartupClock::capture();
    ed_mac::run(startup);
}
