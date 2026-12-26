#!/usr/bin/env python3
"""Run the actual Rust workspace preview and backup proof in a fresh cluster."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import uuid
from qualify_workspace_postgres import PostgresFixture, ADMIN, RUNTIME, SCHEMA, TOOLS, schemas


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin-dir', required=True, type=Path)
    parser.add_argument('--share-dir', type=Path)
    parser.add_argument('--rust-test-binary', required=True, type=Path)
    parser.add_argument('--confirm-disposable-fixture', required=True, action='store_true')
    args = parser.parse_args()
    if os.geteuid() == 0:
        parser.error('ordinary user only')
    bin_dir = args.bin_dir.resolve(strict=True)
    share = args.share_dir.resolve(strict=True) if args.share_dir else None
    binary = args.rust_test_binary.resolve(strict=True)
    if any(not (bin_dir / tool).is_file() or not os.access(bin_dir / tool, os.X_OK) for tool in TOOLS):
        parser.error('trusted PostgreSQL executables required')
    if not binary.is_file() or not os.access(binary, os.X_OK):
        parser.error('trusted compiled Rust test binary required')
    os.umask(0o077)
    directory = Path(tempfile.mkdtemp(prefix='workboard-pg-rust-')).resolve()
    fixture = PostgresFixture(bin_dir, share, directory)
    try:
        fixture.start()
        fixture.bootstrap(schemas()[1])
        instance = str(uuid.uuid4())
        fixture.sql(ADMIN, f'ALTER SCHEMA {SCHEMA} RENAME TO workboard_pg_preview;'
                    'CREATE TABLE workboard_pg_preview.preview_identity(singleton bigint PRIMARY KEY CHECK(singleton=1), application text NOT NULL, version bigint NOT NULL, instance text NOT NULL);'
                    f"INSERT INTO workboard_pg_preview.preview_identity VALUES(1,'workboard-pg-preview',1,'{instance}');"
                    f'GRANT SELECT ON workboard_pg_preview.preview_identity TO {RUNTIME};')
        # Synthetic credentials pass only via a private child stdin pipe. The
        # child never receives a DSN or arbitrary host and checks cluster ID.
        result = subprocess.run([str(binary), '--exact', 'workspace_preview::postgres_preview::tests::real_sqlite_and_postgres', '--ignored', '--nocapture'],
                                input=json.dumps({'port': fixture.port, 'root': str(directory), 'bin_dir': str(bin_dir), 'instance': instance, 'admin': fixture.passwords[ADMIN], 'runtime': fixture.passwords[RUNTIME]}),
                                text=True, capture_output=True, env=fixture.env, timeout=120)
        if result.returncode != 0 or '1 passed; 0 failed' not in result.stdout:
            raise RuntimeError('actual Rust method fixture failed; raw child output withheld')
        print(result.stdout, end='')
    finally:
        fixture.stop()
        shutil.rmtree(directory)
    print('PASS: Rust method fixture and confirmed disposable teardown')


if __name__ == '__main__':
    main()
