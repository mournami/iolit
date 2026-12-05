//! The "YouTube WS" modes of Flowseal 2.0: variants of the one profile that
//! handles video from `googlevideo.com`. Strategies are compiled with the
//! default mode of `service.bat`; the other modes ship next to them in the
//! bundle (`youtube-ws.json`, signed with the rest) and the service swaps the
//! profile and its global options when the user picks one.
use crate::{Strategy, strategy};
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::Path};

pub const FILE: &str = "youtube-ws.json";
/// The mode id for "no such profile at all".
pub const DISABLED: &str = "disabled";
const MAX_MODES: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Modes {
    /// Format version; only 1 exists.
    pub schema: u32,
    /// The mode the strategies in this bundle were compiled with.
    pub default: String,
    pub modes: Vec<Mode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mode {
    pub id: String,
    /// Global engine options the profile needs.
    pub options: Vec<String>,
    /// The profile itself, without `--new`; empty for the disabled mode.
    pub profile: Vec<String>,
}

impl Modes {
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        let modes: Self = serde_json::from_slice(bytes).context("youtube-ws.json повреждён")?;
        modes.validate()?;
        Ok(modes)
    }

    /// The bundle's modes; `None` for bundles without the file.
    pub fn load(root: &Path) -> Result<Option<Self>> {
        match std::fs::read(root.join(FILE)) {
            Ok(bytes) => Self::parse(&bytes).map(Some),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn validate(&self) -> Result<()> {
        if self.schema != 1 {
            bail!("Неизвестная версия youtube-ws.json: {}", self.schema);
        }
        if self.modes.is_empty() || self.modes.len() > MAX_MODES {
            bail!("В youtube-ws.json должно быть от 1 до {MAX_MODES} режимов");
        }
        let mut ids = HashSet::new();
        for mode in &self.modes {
            if !strategy::valid_id(&mode.id) || !ids.insert(&mode.id) {
                bail!("Некорректный или повторный режим YouTube: {}", mode.id);
            }
            if mode
                .options
                .iter()
                .chain(&mode.profile)
                .any(|a| !a.starts_with("--") || a == "--new" || a.contains(['\n', '\r', '\0']))
            {
                bail!("Недопустимый аргумент в режиме YouTube {}", mode.id);
            }
        }
        // Switching replaces the default profile, so there must be one.
        if self.get(&self.default).is_none_or(|m| m.profile.is_empty()) {
            bail!("В youtube-ws.json нет профиля режима по умолчанию");
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Mode> {
        self.modes.iter().find(|m| m.id == id)
    }

    /// `strategy` with the default mode's profile and options replaced by
    /// those of `id`. A strategy without the default profile is returned as
    /// it is.
    pub fn apply(&self, strategy: &Strategy, id: &str) -> Result<Strategy> {
        let chosen = self.get(id).context("Неизвестный режим YouTube")?;
        let default = self
            .get(&self.default)
            .context("Нет режима YouTube по умолчанию")?;
        let mut out = strategy.clone();
        if id == self.default {
            return Ok(out);
        }
        let args = &mut out.arguments;
        let length = default.profile.len();
        let Some(mut at) = (0..args.len()).find(|&at| {
            args[at..].starts_with(&default.profile)
                && args.get(at + length).is_none_or(|a| a == "--new")
        }) else {
            return Ok(out);
        };
        if !chosen.profile.is_empty() {
            args.splice(at..at + length, chosen.profile.iter().cloned());
        } else if at + length < args.len() {
            args.drain(at..=at + length);
        } else {
            at = at.saturating_sub(1);
            args.truncate(at);
        }
        // Global options stay where they were: Lua files load in order.
        let mut insert = None;
        for option in &default.options {
            if let Some(i) = args.iter().position(|a| a == option) {
                args.remove(i);
                insert = Some(insert.map_or(i, |first: usize| first.min(i)));
            }
        }
        let mut insert = insert.unwrap_or(0);
        for option in &chosen.options {
            // Repeated flags are fine, as in Flowseal; winws2 refuses a blob
            // defined twice.
            if let Some(name) = blob_name(option) {
                if args.contains(option) {
                    continue;
                }
                if args.iter().any(|a| blob_name(a) == Some(name)) {
                    bail!(
                        "Режим YouTube {id} не совместим со стратегией: данные {name} уже заняты"
                    );
                }
            }
            args.insert(insert, option.clone());
            insert += 1;
        }
        Ok(out)
    }
}

fn blob_name(arg: &str) -> Option<&str> {
    arg.strip_prefix("--blob=")?.split(':').next()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    fn modes() -> Modes {
        let mode = |id: &str, options: &[&str], profile: &[&str]| Mode {
            id: id.into(),
            options: list(options),
            profile: list(profile),
        };
        Modes {
            schema: 1,
            default: "a".into(),
            modes: vec![
                mode(DISABLED, &[], &[]),
                mode("a", &["--lua-init=@@lua/ws.lua"], &["--name=WS", "--x=a"]),
                mode(
                    "b",
                    &["--lua-init=@@lua/ws.lua", "--blob=gz:0x00"],
                    &["--name=WS", "--x=b", "--y"],
                ),
            ],
        }
    }

    fn strategy(args: &[&str]) -> Strategy {
        Strategy {
            id: "general".into(),
            name: "general".into(),
            description: String::new(),
            supported: true,
            arguments: list(args),
        }
    }

    #[test]
    fn swaps_the_profile_and_its_options_in_place() {
        let s = strategy(&[
            "--wf-tcp-out=443",
            "--lua-init=@@lua/ws.lua",
            "--lua-init=@@lua/lib.lua",
            "--name=WS",
            "--x=a",
            "--new",
            "--name=TLS",
        ]);
        let modes = modes();
        assert_eq!(modes.apply(&s, "a").unwrap().arguments, s.arguments);
        assert_eq!(
            modes.apply(&s, "b").unwrap().arguments,
            [
                "--wf-tcp-out=443",
                "--lua-init=@@lua/ws.lua",
                "--blob=gz:0x00",
                "--lua-init=@@lua/lib.lua",
                "--name=WS",
                "--x=b",
                "--y",
                "--new",
                "--name=TLS",
            ]
        );
        assert_eq!(
            modes.apply(&s, DISABLED).unwrap().arguments,
            ["--wf-tcp-out=443", "--lua-init=@@lua/lib.lua", "--name=TLS"]
        );
        // The profile may be the last one.
        let last = strategy(&["--name=TLS", "--new", "--name=WS", "--x=a"]);
        assert_eq!(
            modes.apply(&last, DISABLED).unwrap().arguments,
            ["--name=TLS"]
        );
        // A strategy without it is left alone; unknown modes are refused.
        let other = strategy(&["--name=TLS"]);
        assert_eq!(modes.apply(&other, "b").unwrap().arguments, other.arguments);
        assert!(modes.apply(&s, "c").is_err());
        // A blob of the same name with other bytes cannot be defined twice.
        let taken = strategy(&["--blob=gz:0xFF", "--name=WS", "--x=a"]);
        assert!(modes.apply(&taken, "b").is_err());
    }

    #[test]
    fn broken_files_are_refused() {
        let good = modes();
        good.validate().unwrap();
        for broken in [
            Modes {
                schema: 2,
                ..good.clone()
            },
            Modes {
                default: DISABLED.into(),
                ..good.clone()
            },
            Modes {
                default: "c".into(),
                ..good.clone()
            },
            Modes {
                modes: vec![good.modes[1].clone(), good.modes[1].clone()],
                ..good.clone()
            },
        ] {
            assert!(broken.validate().is_err(), "{broken:?}");
        }
    }
}
