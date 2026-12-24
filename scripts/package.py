# Copyright (C) 2026 nwdxlgzs (GitHub @nwdxlgzs)
# SPDX-License-Identifier: AGPL-3.0-only
# See LICENSE for terms and warranty disclaimer.
"""Prepare independent desktop executables. Never publish local data or acceptance records."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[1]
DOCS = ('docs/mock-tasks.png', 'docs/mock-preview.png', 'docs/mock-html.png', 'LICENSE', 'README.md', '用户协议与免责声明.txt', '验证报告.md', 'THIRD_PARTY_NOTICES.txt')
# Keep this explicit. Logs, local backups and even unexpected files in src/ stay private.
SOURCES = '''
.cargo/config.toml .gitignore .gitattributes Cargo.lock Cargo.toml
build-linux.sh build.ps1 build.rs run.ps1 scripts/package.py
assets/WQY-LICENSE.txt assets/app.ico assets/app.png assets/mock-night.jpg
assets/mock-night.webp assets/wqy-microhei.ttc
src/archive.css src/archive.js src/catalog.rs src/clients.rs src/documents.rs
src/engine.rs src/exchange.rs src/files.rs src/history.rs src/main.rs
src/platform.rs src/retention.rs src/tests.rs src/ui.rs
src/clients/database.rs src/clients/formats.rs src/clients/harness.rs
src/clients/minimax.rs src/clients/tests.rs
src/documents/archive.rs src/documents/tests.rs src/documents/archive/tests.rs
src/exchange/activity.rs src/exchange/activity/tests.rs
src/ui/agreement.rs src/ui/agreement/tests.rs src/ui/license.rs
src/ui/backups.rs src/ui/layout_tests.rs src/ui/reader.rs src/ui/transfer.rs
src/ui/reader/history_view.rs src/ui/reader/tests.rs src/ui/reader/history_view/tests.rs
'''.split()


def check_content(name, data):
    """Reject common build-path leaks. This does not replace review of new inputs."""
    lower = data.lower()
    for prefix in (ROOT, Path.home(), os.environ.get('CARGO_HOME'), os.environ.get('RUSTUP_HOME')):
        if not prefix or not Path(prefix).is_absolute() or len(str(prefix)) < 4:
            continue
        for value in (str(prefix), Path(prefix).as_posix()):
            for encoding in ('utf-8', 'utf-16le'):
                if value.encode(encoding).lower() in lower:
                    raise ValueError(f'{name} contains a local build path')
    if not data:
        raise ValueError(f'Empty file: {name}')


def read_source(name):
    path = ROOT / name
    if path.resolve(strict=True) != path or not path.is_file():
        raise ValueError(f'Expected a regular project file: {name}')
    data = path.read_bytes()
    check_content(name, data)
    return data


def save_zip(path, items):
    with zipfile.ZipFile(path, 'w') as archive:
        for name, data in sorted(items.items()):
            member = zipfile.ZipInfo(name)
            member.create_system = 3
            member.external_attr = (0o100755 if name.endswith(('.sh', '.exe')) else 0o100644) << 16
            archive.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED, compresslevel=7)
    with zipfile.ZipFile(path) as archive:
        if archive.namelist() != sorted(items) or any(archive.read(k) != v for k, v in items.items()):
            raise ValueError(f'ZIP verification failed: {path.name}')


def standalone(path, platform):
    data = path.read_bytes()
    check_content(platform, data)
    if platform == 'windows':
        offset = int.from_bytes(data[60:64], 'little')
        if data[:2] != b'MZ' or data[offset:offset + 6] != b'PE\0\0\x64\x86':
            raise ValueError('Expected Windows x64 executable')
    else:
        machine = 183 if platform == 'linux_arm64' else 62
        if data[:6] != b'\x7fELF\x02\x01' or int.from_bytes(data[18:20], 'little') != machine:
            raise ValueError(f'Wrong executable format for {platform}')
    for document in ('LICENSE', '用户协议与免责声明.txt', 'THIRD_PARTY_NOTICES.txt'):
        if read_source(document) not in data:
            raise ValueError(f'{platform} lacks the current embedded {document}')
    return data


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--windows', type=Path, help='Windows x64 executable')
    parser.add_argument('--linux', type=Path, help='Linux x64 executable')
    parser.add_argument('--linux-arm64', type=Path, help='Linux ARM64 executable')
    parser.add_argument('--source', action='store_true', help='Also create a separate local source archive')
    parser.add_argument('--out', type=Path, default=ROOT / 'dist')
    args = parser.parse_args()
    names = {'windows': 'WorkBuddyManager.exe', 'linux': 'WorkBuddyManager-linux-x64',
             'linux_arm64': 'WorkBuddyManager-linux-arm64'}
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out) as tmp:
        stage = Path(tmp)
        for platform, name in names.items():
            path = getattr(args, platform)
            if path:
                exe = stage / name
                exe.write_bytes(standalone(path, platform))
                exe.chmod(0o755)
        if args.source or not any(stage.iterdir()):
            files = {name: read_source(name) for name in [*SOURCES, *DOCS]}
            version = re.search(rb'^version = "(\d+\.\d+\.\d+)"', files['Cargo.toml'], re.M)[1].decode()
            save_zip(stage / f'WorkBuddyManager-{version}-source.zip', files)
        for item in sorted(stage.iterdir()):
            digest = hashlib.sha256(item.read_bytes()).hexdigest()
            item.replace(args.out / item.name)
            print(f'{digest}  {item.name}')


if __name__ == '__main__':
    main()
