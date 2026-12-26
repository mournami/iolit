"""Exercise the Telegram release path without GitHub or Telegram credentials."""
from contextlib import redirect_stdout
import importlib.util
import io
import json
import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("telegram_release", ROOT / "scripts/telegram_release.py")
tg = importlib.util.module_from_spec(spec)
with patch.dict(os.environ, GITHUB_REPOSITORY="iolitapp/iolit"):
    spec.loader.exec_module(tg)


class TelegramReleaseTests(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.summary = Path(directory.name) / "summary.md"
        self.env = dict(GITHUB_STEP_SUMMARY=str(self.summary), RELEASE_TAG="v0.7.0",
                        PREVIEW="false", TELEGRAM_BOT_TOKEN="test-token")
        self.release = dict(id=79, tag_name="v0.7.0", draft=False, prerelease=False,
                            body="- **Изменение**\n\nСкачайте **Iolit-Setup.exe** ниже.")

    def run_job(self, **env):
        with patch.dict(os.environ, self.env | env, clear=True), redirect_stdout(io.StringIO()):
            tg.main()

    def test_release_notes(self):
        notes = (ROOT / "docs/releases/0.7.0.md").read_text()
        notes = "<!-- macos-pending -->\n> [!IMPORTANT]\n<!-- /macos-pending -->\n" + notes
        post = tg.message("v0.7.0", notes + "\nСкачайте **Iolit-Setup.exe** ниже.")
        self.assertEqual(post["chat_id"], "@iolitdev")
        text = post["text"]
        self.assertTrue(text.startswith("<b>Iolit 0.7.0</b>"))
        self.assertIn("macOS ARM64 выйдет отдельно", text)
        self.assertEqual(text.count("Что нового"), 1)
        self.assertEqual(text.count("• "), 5)
        self.assertIn("<code>iolitctl preview</code>", text)
        self.assertIn('<a href="https://github.com/iolitapp/iolit/', text)
        for hidden in ["[!IMPORTANT]", "##", "Установка", "Iolit-Setup.exe", "<!--"]:
            self.assertNotIn(hidden, text)
        button = post["reply_markup"]["inline_keyboard"][0][0]
        self.assertEqual(button["url"], "https://github.com/iolitapp/iolit/releases/tag/v0.7.0")

    @patch.object(tg, "send")
    @patch.object(tg.subprocess, "check_output")
    def test_migration_preview(self, command, send):
        notes = (ROOT / "docs/releases/0.7.1.md").read_text()
        command.return_value = json.dumps(self.release | dict(tag_name="v0.7.1", body=notes))
        self.run_job(RELEASE_TAG="v0.7.1", PREVIEW="true")
        command.assert_called_once_with(
            ["gh", "api", "repos/iolitapp/iolit/releases/tags/v0.7.1"], input=None)
        send.assert_not_called()
        summary = self.summary.read_text()
        self.assertIn("https://github.com/iolitapp/iolit/releases/tag/v0.7.1", summary)
        self.assertIn('<a href="https://github.com/iolitapp/iolit">', summary)

    def test_custom_notes_and_length(self):
        text = tg.message("v0.8.0", "Пример <test> &\n" + "💎" * 4000)["text"]
        self.assertIn("Пример &lt;test&gt; &amp;", text)
        self.assertIn("Полный список", text)
        self.assertLessEqual(len(text.encode("utf-16-le")) // 2, 4096)
        self.assertIn("Новая версия", tg.message("v0.8.0", "")["text"])

    @patch.object(tg, "github")
    @patch.object(tg, "send")
    def test_preview_and_missing_secret_do_not_send_or_edit(self, send, github):
        github.return_value = self.release
        self.run_job(PREVIEW="true")
        self.run_job(TELEGRAM_BOT_TOKEN="")
        summary = self.summary.read_text()
        self.assertIn("Предпросмотр", summary)
        self.assertIn("Нет TELEGRAM_BOT_TOKEN", summary)
        self.assertNotIn("Iolit-Setup.exe", summary)
        self.assertNotIn("test-token", summary)
        send.assert_not_called()
        self.assertTrue(all(call.args == ("tags/v0.7.0",) for call in github.call_args_list))

    @patch.object(tg, "github")
    @patch.object(tg, "send")
    def test_only_stable_versions(self, send, github):
        for tag in ["app", "router", "bundle", "v0.7.0-rc1", "v0.7.0/../"]:
            with self.assertRaises(SystemExit):
                self.run_job(RELEASE_TAG=tag)
        github.assert_not_called()
        for change in [dict(draft=True), dict(prerelease=True), dict(tag_name="v0.6.4")]:
            github.return_value = self.release | change
            with self.assertRaises(SystemExit):
                self.run_job()
        send.assert_not_called()

    @patch.object(tg, "github")
    @patch.object(tg, "urlopen")
    def test_send_then_skip_duplicate(self, urlopen, github):
        github.return_value = self.release
        urlopen.return_value.__enter__.return_value.read.return_value = json.dumps(
            {"ok": True, "result": {"message_id": 321}})
        self.run_job()
        req = urlopen.call_args.args[0]
        self.assertEqual(req.full_url, "https://api.telegram.org/bottest-token/sendMessage")
        self.assertEqual(json.loads(req.data)["chat_id"], "@iolitdev")
        path, notes = github.call_args.args
        self.assertEqual(path, "79")
        self.assertTrue(notes.startswith(self.release["body"]))
        self.assertIn("<!-- iolitdev:telegram-message=321 -->", notes)
        github.return_value = self.release | dict(body=notes)
        self.run_job()
        urlopen.assert_called_once()
        self.assertIn("Уже опубликовано в https://t.me/iolitdev/321", self.summary.read_text())

    @patch.object(tg, "github")
    @patch.object(tg, "urlopen")
    def test_uncertain_delivery_no_retry_or_token_log(self, urlopen, github):
        github.return_value = self.release
        urlopen.side_effect = TimeoutError("test-token")
        with self.assertRaises(SystemExit) as error:
            self.run_job()
        self.assertNotIn("test-token", str(error.exception))
        github.assert_called_once_with("tags/v0.7.0")
        urlopen.assert_called_once()

    @patch.object(tg, "github")
    @patch.object(tg, "send", return_value=321)
    def test_preserve_concurrent_edit(self, send, github):
        github.side_effect = [self.release, self.release | dict(body="New notes")]
        with self.assertRaisesRegex(SystemExit, "Описание"):
            self.run_job()
        self.assertEqual(github.call_count, 2)


if __name__ == "__main__":
    unittest.main()
