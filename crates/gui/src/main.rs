fn main() {
    let state = tbe_gui::AppState::new();
    println!(
        "trading-bot-gui shell: screen={:?} (egui window lands in the GUI step)",
        state.screen
    );
}
