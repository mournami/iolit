"""Announce a public Iolit release without running the support bot."""
import json
import os
import re
import subprocess
from html import escape
from http.client import HTTPException
from pathlib import Path
from urllib.error import HTTPError
from urllib.request import Request, urlopen

REPO = os.environ.get("GITHUB_REPOSITORY", "iolitapp/iolit")
CHANNEL = "@iolitdev"
MARKER = re.compile(r"<!-- iolitdev:telegram-message=(\d+) -->")
PENDING = re.compile(r"<!-- macos-pending -->.*?<!-- /macos-pending -->", re.S)


def inline(text):
    """Render the subset of Markdown used in docs/releases as Telegram HTML."""
    def render(match):
        bold, code, label, link = match.groups()
        if bold:
            return f"<b>{bold}</b>"
        if code:
            return f"<code>{code}</code>"
        return f'<a href="{link}">{label}</a>'

    return re.sub(r"\*\*([^*]+)\*\*|`([^`]+)`|\[([^\]]+)\]\((https://[^\s)]+)\)",
                  render, escape(text))


def message(tag, notes):
    version = tag[1:]
    lines = [f"<b>Iolit {version}</b>"]
    if PENDING.search(notes):
        lines.append("macOS ARM64 выйдет отдельно. GitHub Actions пока не выделил машину для сборки.")
    changes = []
    for line in MARKER.sub("", PENDING.sub("", notes)).splitlines():
        line = line.strip()
        if re.match(r"^#{1,6} +Установка\b|^Скачайте \*\*Iolit-Setup\.exe\*\*", line, re.I):
            break
        if not line or re.match(r"^#{1,6} +Что нового\b", line, re.I):
            continue
        changes.append(re.sub(r"^[-*] +", "• ", re.sub(r"^#{1,6} +", "", line)))
    if changes:
        lines.append("<b>Что нового</b>")
        # Bound the raw text before adding markup. Telegram counts UTF-16
        # units after parsing and an emoji can occupy two.
        remaining = 3800
        for line in changes:
            encoded = line.encode("utf-16-le")
            if len(encoded) // 2 > remaining:
                if remaining > 80:
                    lines.append(inline(encoded[:2 * remaining].decode("utf-16-le", "ignore")) + "…")
                lines.append("Полный список изменений — на странице релиза.")
                break
            lines.append(inline(line))
            remaining -= len(encoded) // 2 + 2
    else:
        lines.append("Новая версия доступна для скачивания.")
    return {
        "chat_id": CHANNEL,
        "text": "\n\n".join(lines),
        "parse_mode": "HTML",
        "link_preview_options": {"is_disabled": True},
        "reply_markup": {"inline_keyboard": [[{
            "text": f"Скачать Iolit {version}",
            "url": f"https://github.com/{REPO}/releases/tag/{tag}",
        }]]},
    }


def send(token, payload):
    try:
        req = Request(f"https://api.telegram.org/bot{token}/sendMessage",
                      data=json.dumps(payload).encode(),
                      headers={"Content-Type": "application/json"})
        with urlopen(req, timeout=20) as response:
            result = json.load(response)
        if result.get("ok") and isinstance(result["result"]["message_id"], int):
            return result["result"]["message_id"]
    except HTTPError as exc:
        raise SystemExit(f"Telegram HTTP {exc.code}. Проверьте токен и права бота в канале.") from None
    except (HTTPException, OSError, ValueError, KeyError, TypeError, AttributeError):
        # The request URL contains the bot token. Never print it or retry POST.
        pass
    raise SystemExit("Нет подтверждения Telegram. Перед повтором проверьте канал.")


def github(path, body=None):
    data = json.dumps({"body": body}).encode() if body is not None else None
    flags = ["--method", "PATCH", "--input", "-"] if data else []
    return json.loads(subprocess.check_output(
        ["gh", "api", f"repos/{REPO}/releases/{path}", *flags], input=data))


def main():
    token = os.environ.pop("TELEGRAM_BOT_TOKEN", "").strip()
    tag = os.environ["RELEASE_TAG"]
    if not re.fullmatch(r"v[0-9]{1,9}\.[0-9]{1,9}\.[0-9]{1,9}", tag):
        raise SystemExit("Укажите тег версии в формате v0.7.0.")
    release = github(f"tags/{tag}")
    if release["tag_name"] != tag or release["draft"] or release["prerelease"]:
        raise SystemExit("Нужен опубликованный стабильный релиз.")
    notes = release["body"] or ""
    payload = message(tag, notes)
    button = payload["reply_markup"]["inline_keyboard"][0][0]
    with Path(os.environ["GITHUB_STEP_SUMMARY"]).open("a", encoding="utf-8") as summary:
        print(payload["text"].replace("\n", "<br>"), file=summary)
        print(f"\n[{button['text']}]({button['url']})\n", file=summary)
        previous = MARKER.search(notes)
        if previous:
            print(f"Уже опубликовано в https://t.me/iolitdev/{previous[1]}", file=summary)
            return
        if os.environ.get("PREVIEW") != "false":
            print("Предпросмотр. Сообщение не отправлено.", file=summary)
            return
        if not token:
            print("::warning::Добавьте TELEGRAM_BOT_TOKEN и запустите Telegram release вручную.")
            print("Нет TELEGRAM_BOT_TOKEN. Сообщение не отправлено.", file=summary)
            return
        message_id = send(token, payload)
        print(f"Опубликовано в https://t.me/iolitdev/{message_id}", file=summary)
    # Do not overwrite edits made while sending (e.g. delayed Mac assets).
    marker = f"<!-- iolitdev:telegram-message={message_id} -->"
    print(f"Пост отправлен. Если запись отметки не удастся, добавьте в описание релиза {marker}")
    path = str(release["id"])
    current = github(path)
    if current["body"] != release["body"]:
        raise SystemExit("Описание успело измениться. Добавьте отметку вручную, не повторяйте отправку.")
    github(path, notes.rstrip() + "\n\n" + marker + "\n")


if __name__ == "__main__":
    main()
