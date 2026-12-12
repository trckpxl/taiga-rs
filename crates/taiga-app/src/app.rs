//! Main application window and UI state.

/// Application state owned by the eframe event loop.
pub struct TaigaApp {
    /// Services currently wired up, shown in the sidebar.
    services: Vec<taiga_core::ServiceId>,
}

impl TaigaApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Customize egui style here (cc.egui_ctx.set_style / set_fonts).
        let _ = cc;
        Self {
            services: taiga_core::ServiceId::ALL.to_vec(),
        }
    }
}

impl eframe::App for TaigaApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::Panel::top("top_panel").show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.strong("Taiga");
                ui.separator();
                ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).weak());
            });
            ui.add_space(4.0);
        });

        egui::Panel::bottom("bottom_panel").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Ready").weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(egui::RichText::new("egui/glow · GPL-3.0-or-later").weak());
                });
            });
        });

        egui::Panel::left("services_panel")
            .resizable(true)
            .default_size(200.0)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("SERVICES").strong().small());
                ui.add_space(4.0);
                for service in &self.services {
                    ui.label(format!("• {service}"));
                }
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Library, sync and recognition land in the next phases.")
                        .weak()
                        .small(),
                );
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(12.0);
            ui.heading("Welcome to Taiga");
            ui.add_space(8.0);
            ui.label(
                "Cross-platform anime tracker rewritten in pure Rust. \
                 This build is the Phase 0 scaffold: workspace, CI and \
                 releases are in place.",
            );
            ui.add_space(12.0);
            ui.label(
                egui::RichText::new(
                    "Roadmap: SQLite storage → AniList/MyAnimeList sync → \
                     recognition engine → full UI.",
                )
                .weak(),
            );
        });
    }
}
