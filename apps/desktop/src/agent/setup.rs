// SPDX-License-Identifier: GPL-3.0-or-later

//! The model provider: the form that asks for it, and the file and keychain it is kept in.

use std::path::PathBuf;

use eframe::egui;
use eframe::egui::{RichText, Ui};
use qs_models::{KeyStore, Keychain, ProviderConfig, ProviderKind, Secret};

use super::AgentPanel;
use crate::strings::Text;
use crate::theme::{Theme, Token};

/// The provider form's fields.
pub(super) struct Setup {
    kind: ProviderKind,
    model: String,
    base_url: String,
    /// A key typed and not yet saved; never shown again once saved.
    pub(super) key: String,
    /// Whether the form is open over a saved configuration.
    pub(super) open: bool,
    error: Option<String>,
}

impl Setup {
    /// The form for `config`, or for Anthropic's default with none.
    pub(super) fn of(config: Option<&ProviderConfig>) -> Self {
        let config = config.cloned().unwrap_or_else(ProviderConfig::anthropic);
        Self {
            kind: config.kind,
            model: config.model,
            base_url: config.base_url.unwrap_or_default(),
            key: String::new(),
            open: false,
            error: None,
        }
    }

    /// The configuration the form says.
    pub(super) fn config(&self) -> ProviderConfig {
        let mut config = ProviderConfig::new(self.kind, self.model.trim());
        let url = self.base_url.trim();
        if !url.is_empty() {
            config.base_url = Some(url.to_owned());
        }
        config
    }
}

/// What a setup field holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FieldKind {
    /// Text shown as typed.
    Plain,
    /// A key, hidden as it is typed.
    Secret,
}

/// A labelled text field, named by its label for a screen reader; a secret one hides what is
/// typed.
fn field(ui: &mut Ui, label: Text, value: &mut String, kind: FieldKind) {
    ui.label(label.get());
    let response = ui.add(
        egui::TextEdit::singleline(value)
            .password(kind == FieldKind::Secret)
            .desired_width(f32::INFINITY),
    );
    response.accessible_name(label.get());
}

impl AgentPanel {
    /// Keeps the provider configuration in `file`, reading the one there.
    pub fn set_config_file(&mut self, file: PathBuf) {
        self.config = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok());
        self.setup = Setup::of(self.config.as_ref());
        self.config_file = Some(file);
        self.default_runs();
    }

    /// Uses `config`, keeping it in the configuration file when there is one.
    pub fn set_config(&mut self, config: ProviderConfig) {
        if let Some(file) = &self.config_file {
            let written = serde_json::to_string_pretty(&config)
                .map_err(std::io::Error::other)
                .and_then(|text| {
                    if let Some(folder) = file.parent() {
                        std::fs::create_dir_all(folder)?;
                    }
                    std::fs::write(file, text)
                });
            if let Err(error) = written {
                tracing::warn!(%error, "the agent's provider was not kept");
            }
        }
        self.setup = Setup::of(Some(&config));
        self.config = Some(config);
        self.default_runs();
    }

    /// The provider form; whether Save was pressed.
    pub(super) fn setup_form(&mut self, ui: &mut Ui, theme: &Theme) -> bool {
        let setup = &mut self.setup;
        ui.horizontal_wrapped(|ui| {
            for (kind, text) in [
                (ProviderKind::Anthropic, Text::ProviderAnthropic),
                (ProviderKind::OpenAiCompatible, Text::ProviderOpenAi),
                (ProviderKind::Ollama, Text::ProviderOllama),
            ] {
                if ui.radio_value(&mut setup.kind, kind, text.get()).changed() {
                    let fresh = match kind {
                        ProviderKind::Anthropic => ProviderConfig::anthropic(),
                        other => ProviderConfig::new(other, ""),
                    };
                    setup.model = fresh.model;
                }
            }
        });
        field(ui, Text::AgentModel, &mut setup.model, FieldKind::Plain);
        field(
            ui,
            Text::AgentBaseUrl,
            &mut setup.base_url,
            FieldKind::Plain,
        );
        if setup.kind.needs_key() {
            field(ui, Text::AgentKey, &mut setup.key, FieldKind::Secret);
            theme.muted_wrapped(ui, Text::AgentKeyKept.get());
        }
        if let Some(error) = &setup.error {
            ui.label(RichText::new(error).color(theme.color(Token::StatusError)));
        }
        ui.button(Text::Save.get()).clicked()
    }

    /// Saves the provider form: the key to `keys`, the rest to the configuration file.
    pub fn save_setup(&mut self, keys: &dyn KeyStore) {
        let config = self.setup.config();
        if config.model.is_empty() {
            return;
        }
        let key = std::mem::take(&mut self.setup.key);
        if !key.trim().is_empty()
            && let Err(error) = keys.set(&config.key_name(), &Secret::new(key.trim().to_owned()))
        {
            self.setup.error = Some(error.to_string());
            return;
        }
        self.set_config(config);
    }

    /// Saves the provider form to the OS keychain and the configuration file.
    pub fn save_setup_to_keychain(&mut self) {
        self.save_setup(&Keychain);
    }
}
