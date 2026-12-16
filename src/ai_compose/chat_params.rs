//! Per-chat AI text composition parameters (`textCompositionParameters`,
//! `schema/td_api.tl:197`) and summary formatting matching tdesktop
//! `ComposeAiChatStyle`.
use super::{AiComposeBox, AiComposeMode, AiRequest, StyleList};
use crate::lang::{keys, tr, tr_with};
use crate::translate::{language_name, normalize_code};

/// Default AI text composition parameters configured for a chat
/// (`chat.text_composition_parameters`, `setChatTextCompositionParameters`,
/// `updateChatTextCompositionParameters`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextCompositionParameters {
    pub translate_to_language_code: String,
    pub style_name: String,
    pub add_emojis: bool,
    pub fix_text: bool,
}

impl TextCompositionParameters {
    /// True when at least one transformation is enabled.
    pub fn is_active(&self) -> bool {
        !self.translate_to_language_code.trim().is_empty()
            || !self.style_name.trim().is_empty()
            || self.add_emojis
            || self.fix_text
    }

    /// Trims string fields and turns an all-empty configuration into `None`
    /// (passing `null` in TDLib resets the chat's parameters).
    pub fn normalized(&self) -> Option<Self> {
        let out = Self {
            translate_to_language_code: self.translate_to_language_code.trim().to_string(),
            style_name: self.style_name.trim().to_string(),
            add_emojis: self.add_emojis,
            fix_text: self.fix_text,
        };
        out.is_active().then_some(out)
    }

    /// Which AI Editor tab corresponds to these parameters.
    pub fn mode(&self) -> AiComposeMode {
        if self.fix_text
            && self.translate_to_language_code.trim().is_empty()
            && self.style_name.trim().is_empty()
            && !self.add_emojis
        {
            AiComposeMode::Fix
        } else if !self.translate_to_language_code.trim().is_empty() {
            AiComposeMode::Translate
        } else {
            AiComposeMode::Style
        }
    }

    /// Extracts savable per-chat parameters from the AI Editor's current
    /// selections (`None` when Style is Neutral with Emojify off).
    pub fn from_box(ai: &AiComposeBox) -> Option<Self> {
        match ai.mode() {
            AiComposeMode::Fix => Some(Self {
                fix_text: true,
                ..Default::default()
            }),
            AiComposeMode::Translate => Self {
                translate_to_language_code: ai.translate_to().trim().to_string(),
                style_name: ai.translate_style().name().trim().to_string(),
                add_emojis: ai.add_emojis(),
                fix_text: false,
            }
            .normalized(),
            AiComposeMode::Style => Self {
                translate_to_language_code: String::new(),
                style_name: ai.style().name().trim().to_string(),
                add_emojis: ai.add_emojis(),
                fix_text: false,
            }
            .normalized(),
        }
    }

    /// Builds the `AiRequest` that rewrites composer `markup` according to
    /// these chat parameters.
    pub fn to_ai_request(&self, markup: &str) -> Option<AiRequest> {
        let params = self.normalized()?;
        if params.fix_text
            && params.translate_to_language_code.is_empty()
            && params.style_name.is_empty()
            && !params.add_emojis
        {
            return Some(AiRequest::Fix {
                text: markup.to_string(),
            });
        }
        Some(AiRequest::Compose {
            text: markup.to_string(),
            translate_to: params.translate_to_language_code,
            style_name: params.style_name,
            add_emojis: params.add_emojis,
        })
    }

    /// Human-readable subtitle for the toggle / composer chip, matching
    /// tdesktop `ChatStyleText`.
    pub fn summary_label(&self, styles: &StyleList) -> String {
        let Some(params) = self.normalized() else {
            return String::new();
        };
        if params.fix_text
            && params.style_name.is_empty()
            && params.translate_to_language_code.is_empty()
            && !params.add_emojis
        {
            return tr(keys::AI_COMPOSE_TAB_FIX).to_string();
        }
        let tone = if params.style_name.is_empty() {
            String::new()
        } else {
            styles
                .find(&params.style_name)
                .map(|s| s.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| params.style_name.clone())
        };
        let language = if params.translate_to_language_code.is_empty() {
            String::new()
        } else {
            language_name(
                normalize_code(&params.translate_to_language_code)
                    .unwrap_or(&params.translate_to_language_code),
            )
        };
        let mut result = match (tone.is_empty(), language.is_empty()) {
            (true, true) => String::new(),
            (false, true) => tone,
            (true, false) => language,
            (false, false) => tr_with(
                keys::AI_COMPOSE_CHAT_STYLE_TONE_LANGUAGE,
                &[("tone", &tone), ("language", &language)],
            ),
        };
        let mut append_option = |option: &str| {
            result = if result.is_empty() {
                option.to_string()
            } else {
                tr_with(
                    keys::AI_COMPOSE_CHAT_STYLE_OPTION,
                    &[("style", &result), ("option", option)],
                )
            };
        };
        if params.add_emojis {
            append_option(tr(keys::AI_COMPOSE_EMOJIFY));
        }
        if params.fix_text {
            append_option(tr(keys::AI_COMPOSE_CHAT_STYLE_PROOFREAD));
        }
        result
    }
}

/// Pure helper used by [`AiComposeBox::apply_chat_params`] to resolve canonical
/// language codes cleanly.
pub(super) fn canonical_translate_target(code: &str, fallback: &str) -> String {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        fallback.to_string()
    } else if let Some(norm) = normalize_code(trimmed) {
        norm.to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_compose::TextCompositionStyle;

    fn sample_styles() -> StyleList {
        let mut list = StyleList::default();
        list.set_server(vec![TextCompositionStyle {
            name: "pirate".into(),
            custom_emoji_id: 1,
            title: "Pirate".into(),
            is_custom: true,
            is_creator: false,
            install_count: 5,
            prompt: String::new(),
            creator_user_id: 0,
            english_example: None,
        }]);
        list
    }

    #[test]
    fn normalization_drops_empty_parameters() {
        let empty = TextCompositionParameters {
            translate_to_language_code: "  ".into(),
            style_name: "\t".into(),
            add_emojis: false,
            fix_text: false,
        };
        assert!(!empty.is_active());
        assert_eq!(empty.normalized(), None);

        let spaced = TextCompositionParameters {
            translate_to_language_code: " es ".into(),
            style_name: " pirate ".into(),
            add_emojis: true,
            fix_text: false,
        };
        assert_eq!(
            spaced.normalized(),
            Some(TextCompositionParameters {
                translate_to_language_code: "es".into(),
                style_name: "pirate".into(),
                add_emojis: true,
                fix_text: false,
            })
        );
    }

    #[test]
    fn from_box_and_to_ai_request_cover_all_modes() {
        let mut ai = AiComposeBox::new("Draft text".into(), Some("en"), "de");
        // Style tab with Neutral and emojify off is not savable.
        assert_eq!(TextCompositionParameters::from_box(&ai), None);

        let _ = ai.set_add_emojis(true);
        let emoji_only = TextCompositionParameters::from_box(&ai).expect("emojify saves");
        assert_eq!(
            emoji_only,
            TextCompositionParameters {
                translate_to_language_code: String::new(),
                style_name: String::new(),
                add_emojis: true,
                fix_text: false,
            }
        );
        assert_eq!(
            emoji_only.to_ai_request("Draft"),
            Some(AiRequest::Compose {
                text: "Draft".into(),
                translate_to: String::new(),
                style_name: String::new(),
                add_emojis: true,
            })
        );

        let _ = ai.set_mode(AiComposeMode::Fix);
        let fix = TextCompositionParameters::from_box(&ai).expect("fix saves");
        assert_eq!(fix.mode(), AiComposeMode::Fix);
        assert_eq!(
            fix.to_ai_request("teh draft"),
            Some(AiRequest::Fix {
                text: "teh draft".into()
            })
        );

        let _ = ai.set_mode(AiComposeMode::Translate);
        let _ = ai.set_translate_to("fr");
        let _ = ai.select_translate_style(super::super::StyleChoice::Style("pirate".into()));
        let _ = ai.set_add_emojis(true);
        let translate = TextCompositionParameters::from_box(&ai).expect("translate saves");
        assert_eq!(translate.mode(), AiComposeMode::Translate);
        assert_eq!(
            translate.to_ai_request("Bonjour"),
            Some(AiRequest::Compose {
                text: "Bonjour".into(),
                translate_to: "fr".into(),
                style_name: "pirate".into(),
                add_emojis: true,
            })
        );
    }

    #[test]
    fn summary_label_formats_tdesktop_variants() {
        let styles = sample_styles();
        assert_eq!(
            TextCompositionParameters {
                fix_text: true,
                ..Default::default()
            }
            .summary_label(&styles),
            "Fix"
        );
        assert_eq!(
            TextCompositionParameters {
                style_name: "pirate".into(),
                translate_to_language_code: "es".into(),
                add_emojis: true,
                fix_text: false,
            }
            .summary_label(&styles),
            "Pirate Spanish, emojify"
        );
        assert_eq!(
            TextCompositionParameters {
                style_name: "unknown_custom".into(),
                add_emojis: false,
                fix_text: true,
                ..Default::default()
            }
            .summary_label(&styles),
            "unknown_custom, proofread"
        );
    }

    #[test]
    fn apply_chat_params_populates_box_and_requests_preview() {
        let mut ai = AiComposeBox::new("Hello".into(), Some("en"), "de");
        let params = TextCompositionParameters {
            translate_to_language_code: "es".into(),
            style_name: "pirate".into(),
            add_emojis: true,
            fix_text: false,
        };
        let send = ai.apply_chat_params(&params).expect("requests preview");
        assert_eq!(ai.mode(), AiComposeMode::Translate);
        assert_eq!(ai.translate_to(), "es");
        assert_eq!(ai.translate_style().name(), "pirate");
        assert!(ai.add_emojis());
        assert_eq!(
            send.request,
            AiRequest::Compose {
                text: "Hello".into(),
                translate_to: "es".into(),
                style_name: "pirate".into(),
                add_emojis: true,
            }
        );
    }
}
