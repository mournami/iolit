//! Shell completion. The scripts stay small: each asks `iolitctl __complete`
//! with the words typed so far and gets one `word<TAB>description` per line,
//! so the command list lives only in `help::GROUPS`.
use crate::explain;
use crate::help::GROUPS;
use std::time::Duration;
use zapret_core::{DaemonCommand, ErrorCode, Snapshot, ipc};

pub const SHELLS: [&str; 3] = ["bash", "zsh", "fish"];

/// A slow or stopped service must not freeze the shell.
const WAIT: Duration = Duration::from_millis(800);

const BASH: &str = r#"# bash completion for iolitctl
_iolitctl() {
    local cur=${COMP_WORDS[COMP_CWORD]} line words=()
    if [ "${COMP_WORDS[COMP_CWORD-1]}" = report ]; then
        COMPREPLY=($(compgen -f -- "$cur"))
        return
    fi
    while IFS= read -r line; do
        words+=("${line%%$'\t'*}")
    done < <(iolitctl __complete "${COMP_WORDS[@]:1:COMP_CWORD-1}" 2>/dev/null)
    COMPREPLY=($(compgen -W "${words[*]}" -- "$cur"))
}
complete -F _iolitctl iolitctl
"#;

const ZSH: &str = r#"#compdef iolitctl
_iolitctl() {
    local -a typed candidates
    local line
    if [[ ${words[CURRENT-1]} == report ]]; then
        _files
        return
    fi
    typed=("${(@)words[2,CURRENT-1]}")
    for line in ${(f)"$(iolitctl __complete "${typed[@]}" 2>/dev/null)"}; do
        candidates+=("${line/$'\t'/:}")
    done
    _describe iolitctl candidates
}
# Autoloaded from fpath the file is the completion function itself; sourced
# from .zshrc it registers the function instead.
if [[ $funcstack[1] == _iolitctl ]]; then
    _iolitctl "$@"
else
    compdef _iolitctl iolitctl
fi
"#;

const FISH: &str = r#"# fish completion for iolitctl
function __iolitctl_complete
    set -l typed (commandline -opc)
    set -e typed[1]
    if test (count $typed) -gt 0; and test $typed[-1] = report
        __fish_complete_path (commandline -ct)
        return
    end
    iolitctl __complete $typed 2>/dev/null
end
complete -c iolitctl -f -a '(__iolitctl_complete)'
"#;

pub fn script(shell: &str) -> Option<&'static str> {
    match shell {
        "bash" => Some(BASH),
        "zsh" => Some(ZSH),
        "fish" => Some(FISH),
        _ => None,
    }
}

/// Words that may follow `typed`, flags left out. Lists that only the service
/// knows (strategies, video modes, own sites) are asked for briefly and are
/// empty when it does not answer.
pub async fn candidates(typed: &[String]) -> Vec<(String, String)> {
    let words: Vec<&str> = typed
        .iter()
        .map(String::as_str)
        .filter(|w| !w.starts_with('-'))
        .collect();
    let fixed = |items: &[(&str, &str)]| {
        items
            .iter()
            .map(|(w, d)| ((*w).to_owned(), (*d).to_owned()))
            .collect()
    };
    match words.as_slice() {
        [] => {
            let mut out: Vec<_> = GROUPS
                .iter()
                .flat_map(|g| g.commands)
                .map(|c| (c.name.to_owned(), c.short.to_owned()))
                .collect();
            out.push(("help".into(), "Справка по командам".into()));
            out
        }
        ["help"] => GROUPS
            .iter()
            .flat_map(|g| g.commands)
            .map(|c| (c.name.to_owned(), c.short.to_owned()))
            .collect(),
        ["explain"] => ErrorCode::ALL
            .iter()
            .map(|code| {
                (
                    code.as_str().to_owned(),
                    explain::explain(*code).title.to_owned(),
                )
            })
            .collect(),
        ["domains"] => fixed(&[
            ("add", "добавить сайт"),
            ("remove", "убрать сайт"),
            ("list", "показать список"),
        ]),
        ["telegram"] | ["dns"] | ["auto"] => fixed(&[("on", "включить"), ("off", "выключить")]),
        ["completions"] => SHELLS
            .iter()
            .map(|s| ((*s).to_owned(), String::new()))
            .collect(),
        ["strategy"] => match snapshot().await {
            Some(state) => state
                .strategies
                .into_iter()
                .filter(|s| s.supported)
                .map(|s| (s.id, s.name))
                .collect(),
            None => Vec::new(),
        },
        ["youtube"] => match snapshot().await.and_then(|s| s.youtube_ws) {
            Some(video) => video
                .modes
                .into_iter()
                .map(|mode| {
                    let note = if mode == video.mode {
                        "сейчас"
                    } else if mode == video.default {
                        "по умолчанию"
                    } else {
                        ""
                    };
                    (mode, note.to_owned())
                })
                .collect(),
            None => Vec::new(),
        },
        ["domains", "remove" | "rm"] => {
            let request = ipc::request_command::<Vec<String>>(DaemonCommand::Domains);
            match tokio::time::timeout(WAIT, request).await {
                Ok(Ok(domains)) => domains.into_iter().map(|d| (d, String::new())).collect(),
                _ => Vec::new(),
            }
        }
        _ => Vec::new(),
    }
}

async fn snapshot() -> Option<Snapshot> {
    let request = ipc::request_command::<Snapshot>(DaemonCommand::Snapshot);
    tokio::time::timeout(WAIT, request).await.ok()?.ok()
}

/// One candidate per line; tabs and line breaks inside would break the scripts.
pub fn lines(candidates: &[(String, String)]) -> String {
    let clean = |s: &str| s.replace(['\t', '\n'], " ");
    candidates
        .iter()
        .map(|(word, about)| {
            if about.is_empty() {
                format!("{}\n", clean(word))
            } else {
                format!("{}\t{}\n", clean(word), clean(about))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[tokio::test]
    async fn commands_come_from_the_help() {
        let top = candidates(&[]).await;
        for name in ["on", "select", "explain", "completions", "help"] {
            assert!(top.iter().any(|(w, _)| w == name), "{name}");
        }
        assert_eq!(candidates(&words("--json")).await, top);
        let codes = candidates(&words("explain")).await;
        assert_eq!(codes.len(), ErrorCode::ALL.len());
        assert!(codes.iter().all(|(_, about)| !about.is_empty()));
        assert_eq!(candidates(&words("dns")).await.len(), 2);
        assert!(candidates(&words("on extra")).await.is_empty());
    }

    #[test]
    fn every_shell_has_a_script() {
        for shell in SHELLS {
            assert!(script(shell).unwrap().contains("iolitctl __complete"));
        }
        assert_eq!(
            lines(&[("a\tb".into(), String::new()), ("c".into(), "d".into())]),
            "a b\nc\td\n"
        );
    }
}
