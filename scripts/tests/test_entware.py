"""Exercise the actual Entware transaction against a private directory on Linux.

The fake daemon only sleeps. No SSH, system init, network or firmware changes.
"""
from pathlib import Path
import hashlib
import io
import os
import signal
import subprocess
import tarfile
import tempfile

SRC = Path(__file__).resolve().parents[2] / "crates/iolit-router/src"


def exercise(root):
    opt = root / "opt"
    base = opt / "iolit"
    data = opt / "etc/iolit"
    init = opt / "etc/init.d/S97iolit"
    for name in ("bin/opkg", "etc/init.d/rc.unslung"):
        path = opt / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.touch(mode=0o755)
    binary = root / "zapretd"
    subprocess.run(["cc", "-x", "c", "-", "-o", binary], input=b"""
#include <unistd.h>
int main(void) { for (;;) pause(); }
""", check=True)
    install = (SRC / "entware-install.sh").read_text()
    script = install.replace("@INIT@", (SRC / "entware-init.sh").read_text())
    script = (script.replace("/opt/", f"{opt}/").replace("/var/lib", f"{root}/var/lib")
              .replace("/tmp/iolit-wizard", f"{root}/iolit-wizard")
              .replace("/etc/openwrt_release", f"{root}/etc/openwrt_release")
              .replace("$(id -u)", "0").replace("chown -R 0:0", "true")
              .replace("sleep 1", "sleep 0.1"))
    # No absolute paths for install/remove are allowed outside this fixture.
    assert f"base={base}\n" in script and f"data={data}\n" in script
    assert f"init={init}\n" in script and f'work=$(mktemp -d {opt}/' in script

    def archive(version, broken):
        cli = f'''#!/bin/sh
[ "$IOLIT_ENTWARE" = 1 ] || exit 1
[ -s "{data}/service.pid" ] || exit 1
echo '{{"ok":true}}'
'''
        files = {
            "ARCH": os.uname().machine.encode(),
            "VERSION": version.encode(),
            "init/iolit.init": b"exit 77",
            "install.sh": b"exit 77",
            "init/opt-paths-v1": b"1",
            "bin/iolitctl": b"#!/bin/sh\nexit 1" if broken else cli.encode(),
            "bin/zapretd": binary.read_bytes(),
            "runtime/linux/bin/nfqws2": b"test",
        }
        files["SHA256SUMS"] = "".join(
            f"{hashlib.sha256(body).hexdigest()}  ./{name}\n"
            for name, body in files.items()).encode()
        out = io.BytesIO()
        with tarfile.open(fileobj=out, mode="w:gz") as tar:
            for name, body in files.items():
                entry = tarfile.TarInfo(f"iolit/{name}")
                entry.size = len(body)
                entry.mode = 0o755
                tar.addfile(entry, io.BytesIO(body))
        return out.getvalue()

    def run(version="", broken=False, corrupt=False, ok=True):
        payload = archive(version, broken) if version else b""
        action = hashlib.sha256(payload).hexdigest() if version else "remove"
        result = subprocess.run(["sh", "-c", script, "sh", action],
                                input=payload + (b"!" if corrupt else b""),
                                capture_output=True, timeout=15)
        assert (result.returncode == 0) == ok, (version, result.stderr)
    try:
        run("1", corrupt=True, ok=False)
        assert not base.exists()
        run("1")
        assert init.is_symlink() and (base / "VERSION").read_text() == "1"
        assert not (base / "install.sh").exists()
        (data / "settings").write_text("keep")
        run("2", broken=True, ok=False)
        assert (base / "VERSION").read_text() == "1"
        subprocess.run([init, "status"], check=True)
        run("2")
        assert (base / "VERSION").read_text() == "2"
        subprocess.run([init, "restart"], check=True)
        subprocess.run([init, "status"], check=True)
        run()
        assert not base.exists() and not init.is_symlink()
        assert (data / "settings").read_text() == "keep"
        base.mkdir()
        (base / "foreign").touch()
        run("3", ok=False)
        run(ok=False)
        assert (base / "foreign").exists()
    finally:
        if (data / "service.pid").exists():
            pid = int((data / "service.pid").read_text())
            if Path(f"/proc/{pid}/exe").resolve() == base / "bin/zapretd":
                os.kill(pid, signal.SIGTERM)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        exercise(Path(directory))
    print("Entware install, rollback, restart, removal and ownership checks passed")
