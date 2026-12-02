"""Exercise production rollback/readiness functions with private temporary paths."""
import os
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]


def shell_function(source, name):
    start = source.index(name + '() {')
    end = source.index('\n}', start) + 2
    return source[start:end]


class RollbackReadinessTests(unittest.TestCase):
    def exercise(self, becomes_ready):
        source = (ROOT / 'packaging/linux/install.sh').read_text()
        rollback = shell_function(source, 'rollback')
        # All filesystem destinations, including archive restoration, stay local.
        rollback = rollback.replace('/var/lib/iolit', '"$fixture/data"')
        rollback = rollback.replace('-C / || return', '-C "$fixture" || return')
        functions = shell_function(source, 'wait_ready') + '\n' + rollback
        with tempfile.TemporaryDirectory(prefix='iolit-rollback-test-') as folder:
            fixture = Path(folder)
            previous = fixture / 'transaction/previous/bin'
            previous.mkdir(parents=True)
            (fixture / 'program').mkdir()
            (fixture / 'data').mkdir()
            (fixture / 'transaction/had-program').touch()
            (fixture / 'transaction/was-running').touch()
            with tarfile.open(fixture / 'transaction/system.tar', 'w'):
                pass
            cli = previous / 'iolitctl'
            cli.write_text('''#!/bin/sh
dir=$(dirname "$0")/..
echo checked >> "$dir/checks"
test -f "$dir/ready"
''')
            cli.chmod(0o755)
            setup = '''set -eu
fixture=$IOLIT_TEST_FIXTURE
program=$fixture/program
transaction=$fixture/transaction
source_dir=$fixture
manager=systemd
stop() { :; }
remove_artifacts() { :; }
reload() { :; }
systemctl() {
    test "$1" = reset-failed && test "$2" = iolit
    touch "$fixture/reset-failed"
}
'''
            if becomes_ready:
                setup += '''start() {
    test -f "$fixture/reset-failed"
    (sleep 0.3; touch "$program/ready") >/dev/null 2>&1 &
}
'''
                assertions = '''rollback
test -f "$program/ready"
test ! -d "$transaction"
test "$(wc -l < "$program/checks")" -ge 2
'''
            else:
                # Avoid spending ten seconds on the intentionally failed restore.
                setup += 'start() { test -f "$fixture/reset-failed"; }\nsleep() { :; }\n'
                assertions = '''if rollback; then echo "Premature rollback success"; exit 99; fi
test -d "$transaction"
test -x "$program/bin/iolitctl"
test "$(wc -l < "$program/checks")" -eq 50
'''
            result = subprocess.run(['sh', '-s'], input=setup + functions + '\n' + assertions,
                                    env=dict(os.environ, IOLIT_TEST_FIXTURE=folder),
                                    capture_output=True, text=True, timeout=15)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_rollback_waits_for_delayed_ipc_after_resetting_failed_unit(self):
        self.exercise(True)

    def test_unready_restored_service_retains_transaction_for_retry(self):
        self.exercise(False)


if __name__ == '__main__':
    unittest.main()
