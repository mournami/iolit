#!/usr/bin/env python3
"""Build a standalone test wizard, without the desktop daemon's dependencies.

Uses the real Svelte component, Tauri commands and router library. No demo API.
Archives are explicitly local development inputs, not authenticated releases.
"""
import argparse
import hashlib
import json
import os
import platform
from pathlib import Path
import shutil
import subprocess
import sys
import tomllib


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--offline', action='store_true')
    parser.add_argument('--ci-archives', action='store_true',
                        help='Require both archives from the OpenWrt job for this commit')
    args = parser.parse_args()
    platforms = {('linux', 'x86_64'): 'linux-x86_64', ('win32', 'amd64'): 'windows-x86_64',
                 ('darwin', 'arm64'): 'macos-arm64', ('darwin', 'x86_64'): 'macos-x86_64'}
    system = platforms.get((sys.platform, platform.machine().lower()))
    if not system:
        parser.error('Use Linux x86_64, Windows x64 or macOS on Intel or Apple Silicon')
    root = Path(__file__).resolve().parents[1]
    stage = root / 'work/router-wizard-test-build'
    stage.mkdir(parents=True, exist_ok=True)
    version = tomllib.loads((root / 'Cargo.toml').read_text())['workspace']['package']['version']
    payloads = [root / name for name in (
        'outputs/iolit-openwrt-aarch64-web-recovery-test.tar.gz',
        'outputs/openwrt-ci/iolit-openwrt-armv7-development.tar.gz',
    ) if (root / name).is_file()]
    if args.ci_archives:
        payloads = [root / f'outputs/openwrt-ci/iolit-openwrt-{arch}-development.tar.gz'
                    for arch in ('aarch64', 'armv7')]
        if not all(p.is_file() for p in payloads):
            parser.error('Both OpenWrt CI archives from the same commit are required')
    if not payloads:
        parser.error('Download and unpack the OpenWrt development archives first')
    def quote(value):
        return json.dumps(value.as_posix() if isinstance(value, Path) else str(value), ensure_ascii=False)
    def write(name, text):
        path = stage / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding='utf-8', newline='\n')
    write('Cargo.toml', f'''[package]
name = "iolit-router-wizard-test"
version = "{version}"
edition = "2024"
rust-version = "1.88"
[workspace]
[dependencies]
tauri = {{ version = "2", features = ["tray-icon", "image-png"] }}
serde = {{ version = "1", features = ["derive"] }}
tokio = {{ version = "1", features = ["full"] }}
iolit-router = {{ path = {quote(root / 'crates/iolit-router')} }}
[features]
default = ["custom-protocol"]
custom-protocol = ["tauri/custom-protocol"]
[build-dependencies]
tauri-build = "2"
''')
    write('src/main.rs', f'''#![cfg_attr(windows, windows_subsystem = "windows")]
#[path = {quote(root / 'src-tauri/src/router.rs')}]
mod router;
#[cfg(target_os = "linux")]
#[path = {quote(root / 'src-tauri/src/linux_graphics.rs')}]
mod linux_graphics;
fn main() {{
    if iolit_router::answer_askpass() {{ return; }}
    #[cfg(target_os = "linux")]
    linux_graphics::configure();
    tauri::Builder::default()
        .manage(router::RouterState::default())
        .invoke_handler(tauri::generate_handler![router::router_discover, router::router_state,
            router::router_check,
            router::router_recheck, router::router_install, router::router_uninstall, router::router_setup,
            router::router_open, router::router_forget])
        .run(tauri::generate_context!())
        .expect("Не удалось открыть мастер установки");
}}
''')
    embedded = 'const PAYLOADS: &[&[u8]] = &[\n' + ''.join(f'include_bytes!({quote(p)}),\n' for p in payloads) + '];\n'
    embedded += 'const SIGNED: &[iolit_router::release::Included] = &[];\n'
    write('build.rs', f'''fn main() {{
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("router_payloads.rs"), {quote(embedded)}).unwrap();
    tauri_build::build();
}}
''')
    (stage / 'icons').mkdir(exist_ok=True)
    for ext in ('ico', 'icns'):
        shutil.copyfile(root / f'src-tauri/icons/icon.{ext}', stage / f'icons/icon.{ext}')
    write('tauri.conf.json', json.dumps({
        'productName': 'Iolit Router Wizard Test', 'version': version,
        'identifier': 'io.iolit.router-wizard-test',
        'build': {'frontendDist': str(stage / 'dist')},
        'app': {'windows': [{'label': 'main', 'title': 'Iolit · установка на роутер (локальная проверка)',
                            'width': 1000, 'height': 820, 'minWidth': 720, 'minHeight': 600,
                            'backgroundColor': '#000000'}],
                'security': {'csp': "default-src 'self'; connect-src ipc: http://ipc.localhost; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; font-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'"}},
        'bundle': {'active': False, 'icon': ['icons/icon.png', 'icons/icon.ico', 'icons/icon.icns']},
    }))
    shutil.copyfile(root / 'src-tauri/icons/128x128.png', stage / 'icons/icon.png')
    write('frontend/main.ts', f'''import {{ mount }} from 'svelte';
import RouterWizard from {quote(root / 'ui/src/components/RouterWizard.svelte')};
import {quote(root / 'ui/src/fonts.css')};
import {quote(root / 'ui/src/style.css')};
import {quote(root / 'ui/src/theme.svelte')};
import {{ fitWindow }} from {quote(root / 'ui/src/windowScale.ts')};
const target = document.getElementById('app')!;
fitWindow(target);
mount(RouterWizard, {{target}});
''')
    write('frontend/index.html', '''<!doctype html><html lang="ru"><head><meta charset="UTF-8"><meta name="viewport" content="width=device-width,initial-scale=1"><style>body{overflow:auto!important}#app{height:auto!important;min-height:var(--window-height,100%);overflow:visible!important;max-width:1744px;margin:0 auto;padding:24px 32px 48px}</style></head><body><div id="app"></div><script type="module" src="./main.ts"></script></body></html>''')
    write('vite.config.mjs', f'''import {{ defineConfig }} from 'vite';
import {{ svelte }} from '@sveltejs/vite-plugin-svelte';
export default defineConfig({{ root: {quote(stage / 'frontend')}, base:'./', plugins:[svelte()],
    build:{{outDir:{quote(stage / 'dist')},emptyOutDir:true}} }});
''')
    subprocess.run(['node', str(root / 'node_modules/vite/bin/vite.js'), 'build', '--config', str(stage / 'vite.config.mjs')], cwd=root, check=True)
    env = dict(os.environ)
    env.setdefault('CARGO_TARGET_DIR', str(root / 'target/router-wizard-test'))
    command = ['cargo', 'build', '--manifest-path', str(stage / 'Cargo.toml')]
    if args.ci_archives:
        command.append('--release')
    if args.offline:
        command.append('--offline')
    subprocess.run(command, cwd=root, env=env, check=True)
    target = Path(env['CARGO_TARGET_DIR'])
    if not target.is_absolute():
        target = root / target
    suffix = {'win32': '.exe', 'darwin': '.zip'}.get(sys.platform, '')
    output = root / f'outputs/Iolit-Router-Wizard-{system}{suffix}'
    replacement = output.with_name(output.name + '.new')
    profile = 'release' if args.ci_archives else 'debug'
    if sys.platform == 'darwin':
        cli = [str(root / 'node_modules/.bin/tauri'), 'bundle', '--ci', '--bundles', 'app',
               '--config', '{"bundle":{"active":true}}']
        if profile == 'debug':
            cli.append('--debug')
        subprocess.run(cli, cwd=stage, env=env, check=True)
        app = target / profile / 'bundle/macos/Iolit Router Wizard Test.app'
        # Local test bundle only, without a Developer ID or notarization.
        subprocess.run(['codesign', '--force', '--sign', '-', str(app)], check=True)
        subprocess.run(['codesign', '--verify', '--deep', str(app)], check=True)
        subprocess.run(['ditto', '-c', '-k', '--keepParent', str(app), str(replacement)], check=True)
    else:
        shutil.copy2(target / profile / ('iolit-router-wizard-test' + suffix), replacement)
        if sys.platform == 'linux' and shutil.which('strip'):
            subprocess.run(['strip', str(replacement)], check=True)
        replacement.chmod(0o755)
    # Replacing the inode also works while a previous test window is open.
    replacement.replace(output)
    digest = hashlib.sha256(output.read_bytes()).hexdigest()
    output.with_name(output.name + '.sha256').write_text(f'{digest}  {output.name}\n')
    print(f'Local test wizard: {output}')


if __name__ == '__main__':
    main()
