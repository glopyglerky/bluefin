//! Offline copyright and license notices for the unchanged bundled UI fonts.

use eframe::egui;

/// Original font notices, embedded so they remain readable without a connection.
pub(super) const NOTICES: &str = include_str!("../assets/legal/font-notices.txt");

/// Show the font notices within the Account settings, including before sign-in.
pub(super) fn show(ui: &mut egui::Ui) {
    ui.collapsing("Font licenses", |ui| {
        egui::ScrollArea::vertical()
            .id_salt("font-license-notices")
            .max_height(360.0)
            .show(ui, |ui| {
                ui.add(egui::Label::new(NOTICES).wrap().selectable(true));
            });
    });
}
