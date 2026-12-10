//! Error codes on their way through anyhow errors. A coded error displays as
//! `message [CODE]`, so the code survives every layer that only passes text
//! (the service socket, Tauri, iolitctl, reports); clients show it apart.
use crate::ErrorCode;
use std::fmt;

impl ErrorCode {
    /// Every code, in the order of `docs/ERRORS.md`.
    pub const ALL: [Self; 17] = [
        Self::SvcDown,
        Self::EngineDown,
        Self::EngineFiles,
        Self::WdBusy,
        Self::WdDisabled,
        Self::BypassConflict,
        Self::DnsBlocked,
        Self::DnsSecure,
        Self::NftMissing,
        Self::NftTable,
        Self::QueueMissing,
        Self::QueueBusy,
        Self::StrategyNone,
        Self::TgPort,
        Self::WebToken,
        Self::PfRules,
        Self::NetUplink,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SvcDown => "SVC-DOWN",
            Self::EngineDown => "ENGINE-DOWN",
            Self::EngineFiles => "ENGINE-FILES",
            Self::WdBusy => "WD-BUSY",
            Self::WdDisabled => "WD-DISABLED",
            Self::BypassConflict => "BYPASS-CONFLICT",
            Self::DnsBlocked => "DNS-BLOCKED",
            Self::DnsSecure => "DNS-SECURE",
            Self::NftMissing => "NFT-MISSING",
            Self::NftTable => "NFT-TABLE",
            Self::QueueMissing => "QUEUE-MISSING",
            Self::QueueBusy => "QUEUE-BUSY",
            Self::StrategyNone => "STRATEGY-NONE",
            Self::TgPort => "TG-PORT",
            Self::WebToken => "WEB-TOKEN",
            Self::PfRules => "PF-RULES",
            Self::NetUplink => "NET-UPLINK",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A user-facing message with its code; usable as an anyhow error or context.
#[derive(Debug)]
pub struct Coded {
    pub code: ErrorCode,
    pub message: String,
}

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]", self.message, self.code)
    }
}

impl std::error::Error for Coded {}

pub fn coded(code: ErrorCode, message: impl Into<String>) -> Coded {
    Coded {
        code,
        message: message.into(),
    }
}

/// The first code in the error chain. Contexts are only visible through
/// their text, and a reply relayed from the service is text too, so the
/// `[CODE]` mark counts as well.
pub fn code_of(error: &anyhow::Error) -> Option<ErrorCode> {
    if let Some(coded) = error.downcast_ref::<Coded>() {
        return Some(coded.code);
    }
    error.chain().find_map(|e| {
        e.downcast_ref::<Coded>()
            .map(|c| c.code)
            .or_else(|| marked(&e.to_string()))
    })
}

/// The code in a `… [CODE]` text.
pub fn marked(text: &str) -> Option<ErrorCode> {
    let start = text.rfind('[')?;
    let end = start + text[start..].find(']')?;
    serde_json::from_value(serde_json::Value::String(text[start + 1..end].into())).ok()
}

/// Text and code for an API reply. A code found deeper than the top message
/// is appended, so the text always carries it.
pub fn reply_error(error: &anyhow::Error) -> (String, Option<ErrorCode>) {
    let mut text = error.to_string();
    let code = code_of(error);
    if let Some(code) = code {
        let mark = format!("[{code}]");
        if !text.ends_with(&mark) {
            text = format!("{text} {mark}");
        }
    }
    (text, code)
}

impl crate::ApiResponse {
    /// The service's reply to one command, with the code of a known failure.
    pub fn from_result(result: anyhow::Result<crate::DaemonResponse>) -> Self {
        match result {
            Ok(data) => Self {
                ok: true,
                data: Some(data),
                error: None,
                code: None,
            },
            Err(e) => {
                let (text, code) = reply_error(&e);
                Self {
                    ok: false,
                    data: None,
                    error: Some(text),
                    code,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;

    #[test]
    fn a_code_shows_in_the_text_and_is_found_under_a_context() {
        let error = anyhow::Error::new(coded(ErrorCode::TgPort, "Порт 1443 занят"));
        assert_eq!(error.to_string(), "Порт 1443 занят [TG-PORT]");
        let wrapped = Err::<(), _>(error)
            .context("Прокси не запущен")
            .unwrap_err();
        assert_eq!(code_of(&wrapped), Some(ErrorCode::TgPort));
        assert_eq!(
            reply_error(&wrapped),
            (
                "Прокси не запущен [TG-PORT]".into(),
                Some(ErrorCode::TgPort)
            )
        );
    }

    #[test]
    fn a_code_used_as_context_is_found_and_not_repeated() {
        let error = Err::<(), _>(std::io::Error::other("refused"))
            .with_context(|| coded(ErrorCode::SvcDown, "Служба не отвечает"))
            .unwrap_err();
        assert_eq!(
            reply_error(&error),
            (
                "Служба не отвечает [SVC-DOWN]".into(),
                Some(ErrorCode::SvcDown)
            )
        );
        assert_eq!(reply_error(&anyhow::anyhow!("x")), ("x".into(), None));
        // A reply relayed by the IPC client keeps its code.
        let relayed = anyhow::anyhow!("Порт 1443 занят [TG-PORT]");
        assert_eq!(code_of(&relayed), Some(ErrorCode::TgPort));
        assert_eq!(marked("[не код]"), None);
    }

    #[test]
    fn every_code_is_explained_in_the_docs() {
        let docs = [
            (
                "ERRORS.md",
                include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/ERRORS.md")),
            ),
            (
                "ERRORS.ru.md",
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../docs/ERRORS.ru.md"
                )),
            ),
        ];
        for (name, text) in docs {
            for code in ErrorCode::ALL {
                assert!(
                    text.contains(&format!("| `{code}` |")),
                    "docs/{name} has no row for {code}"
                );
            }
        }
    }

    #[test]
    fn wire_names_match_the_text_names() {
        for code in ErrorCode::ALL {
            assert_eq!(
                serde_json::to_value(code).unwrap(),
                serde_json::json!(code.as_str())
            );
        }
    }
}
