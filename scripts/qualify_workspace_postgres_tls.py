#!/usr/bin/env python3
"""Disposable TLS-only PostgreSQL fixture with generated, private lab CA."""
import argparse
import base64
import hashlib
import json
import os
from pathlib import Path
import secrets
import shutil
import subprocess
import tempfile
import uuid
from qualify_workspace_postgres import PostgresFixture, ADMIN, RUNTIME, DB, HOST, SCHEMA, TOOLS, schemas, pg_sql, require

NAME = 'workboard-fixture.invalid'


def openssl(tool, directory, *args, check=True, input_data=None):
    result = subprocess.run([str(tool), *map(str, args)], input=input_data, text=True, capture_output=True,
                            env={'PATH':'/usr/bin:/bin','HOME':str(directory),'LANG':'C','LC_ALL':'C'}, timeout=30)
    if check and result.returncode:
        raise RuntimeError('isolated certificate fixture tool refused')
    return result


def certificates(tool, root):
    for prefix in ('ca','wrong-ca'):
        openssl(tool, root, 'req','-new','-x509','-newkey','rsa:2048','-nodes','-days','2',
                '-subj',f'/CN={prefix} isolated fixture','-addext','basicConstraints=critical,CA:TRUE',
                '-addext','keyUsage=critical,keyCertSign,cRLSign','-keyout',root/f'{prefix}.key','-out',root/f'{prefix}.pem')
    openssl(tool, root, 'req','-new','-newkey','rsa:2048','-nodes','-subj',f'/CN={NAME}',
            '-keyout',root/'server.key','-out',root/'server.csr')
    extensions='basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName=DNS:'+NAME+',IP:127.0.0.1\n'
    (root/'leaf.ext').write_text(extensions)
    openssl(tool, root, 'x509','-req','-in',root/'server.csr','-CA',root/'ca.pem','-CAkey',root/'ca.key',
            '-CAcreateserial','-days','1','-extfile',root/'leaf.ext','-out',root/'server.pem')
    (root/'issued').mkdir();(root/'index.txt').write_text('');(root/'serial').write_text('01\n')
    (root/'ca.conf').write_text(f'''[ca]
default_ca=fixture
[fixture]
database={root/'index.txt'}
serial={root/'serial'}
new_certs_dir={root/'issued'}
certificate={root/'ca.pem'}
private_key={root/'ca.key'}
default_md=sha256
policy=policy
[policy]
commonName=supplied
[server_ext]
{extensions}''')
    openssl(tool,root,'ca','-batch','-notext','-config',root/'ca.conf','-extensions','server_ext','-in',root/'server.csr',
            '-startdate','20000101000000Z','-enddate','20000102000000Z','-out',root/'expired.pem')
    require(openssl(tool,root,'x509','-in',root/'expired.pem','-checkend','0','-noout',check=False).returncode!=0,
            'synthetic negative leaf is already expired')
    for filename in ('ca.pem','wrong-ca.pem','server.key','server.pem','expired.pem','ca.key','wrong-ca.key'):
        (root/filename).chmod(0o600)


class TLSFixture(PostgresFixture):
    def __init__(self, bin_dir, share_dir, root):
        super().__init__(bin_dir,share_dir,root)
        self.env.update(PGSSLMODE='verify-full',PGSSLROOTCERT=str(root/'ca.pem'),PGCHANNELBINDING='require')

    def start_server(self, expired=False):
        # Fresh private cluster only. No local socket or unencrypted host rule.
        (self.data/'pg_hba.conf').write_text('local all all reject\nhostssl all all 127.0.0.1/32 scram-sha-256\nhostnossl all all 127.0.0.1/32 reject\n')
        self.start_attempted=True
        cert=self.root/('expired.pem' if expired else 'server.pem')
        self.run('pg_ctl','-D',self.data,'-l',self.root/'postgres.log','-w','-t',15,'-o',
                 f"-h {HOST} -p {self.port} -k '' -c max_connections=12 -c ssl=on -c ssl_cert_file={cert} -c ssl_key_file={self.root/'server.key'} -c ssl_min_protocol_version=TLSv1.2",'start')
        if expired:
            # No bypass to authenticate to an expired endpoint. pg_ctl owns
            # this exact private data path; OpenSSL verifies the actual served
            # leaf separately, expecting certificate expiry only.
            require(self.run('pg_ctl','-D',self.data,'status',check=False).returncode==0,'expired-leaf fixture started')
            return
        require(Path(self.sql(ADMIN,'SHOW data_directory;','postgres')).resolve()==self.data.resolve(),'fresh TLS cluster identity')
        require(self.sql(ADMIN,'SHOW listen_addresses;','postgres')==HOST,'literal loopback TLS only')
        require(self.sql(ADMIN,'SHOW password_encryption;','postgres')=='scram-sha-256','SCRAM configured')
        require(self.sql(ADMIN,'SELECT ssl FROM pg_stat_ssl WHERE pid=pg_backend_pid();','postgres')=='t','verified admin TLS and required channel binding')
        print('PostgreSQL '+self.sql(ADMIN,'SHOW server_version;','postgres'),flush=True)


def run_child(binary, fixture, payload, mode):
    data=dict(payload,mode=mode)
    result=subprocess.run([str(binary),'--exact','workspace_preview::postgres_preview::tls_fixture::verified_tls_fixture','--ignored','--nocapture'],
                          input=json.dumps(data),text=True,capture_output=True,env=fixture.env,timeout=60)
    if result.returncode or '1 passed; 0 failed' not in result.stdout:
        raise RuntimeError('actual Rust TLS method fixture failed; raw output withheld')
    print(result.stdout,end='')


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--bin-dir',required=True,type=Path);parser.add_argument('--share-dir',type=Path)
    parser.add_argument('--rust-test-binary',required=True,type=Path);parser.add_argument('--openssl-bin',required=True,type=Path)
    parser.add_argument('--confirm-disposable-fixture',required=True,action='store_true');args=parser.parse_args()
    if os.geteuid()==0:parser.error('ordinary user only')
    bin_dir=args.bin_dir.resolve(strict=True);share=args.share_dir.resolve(strict=True) if args.share_dir else None
    binary=args.rust_test_binary.resolve(strict=True);tool=args.openssl_bin.resolve(strict=True)
    if any(not p.is_file() or not os.access(p,os.X_OK) for p in (binary,tool,*(bin_dir/name for name in TOOLS))):parser.error('trusted matching fixture executables required')
    os.umask(0o077);root=Path(tempfile.mkdtemp(prefix='workboard-pg-tls-')).resolve();fixture=TLSFixture(bin_dir,share,root)
    try:
        certificates(tool,root);fixture.start();fixture.bootstrap(schemas()[1]);instance=str(uuid.uuid4());workspace=str(uuid.uuid4())
        fixture.sql(ADMIN,f'ALTER SCHEMA {SCHEMA} RENAME TO workboard_pg_preview;'
                    'CREATE TABLE workboard_pg_preview.preview_identity(singleton bigint PRIMARY KEY CHECK(singleton=1), application text NOT NULL, version bigint NOT NULL, instance text NOT NULL);'
                    f"INSERT INTO workboard_pg_preview.preview_identity VALUES(1,'workboard-pg-preview',1,'{instance}');"
                    f'GRANT SELECT ON workboard_pg_preview.preview_identity TO {RUNTIME};')
        owner,worker=str(uuid.uuid4()),str(uuid.uuid4());owner_bytes=secrets.token_bytes(32);worker_bytes=secrets.token_bytes(32)
        for principal,kind,raw in ((owner,'human',owner_bytes),(worker,'agent',worker_bytes)):
            fixture.sql(ADMIN,pg_sql('INSERT INTO workboard_pg_preview.principals VALUES(?,?,?,?)',(principal,kind,'synthetic',hashlib.sha256(raw).digest()))+';')
        fixture.sql(ADMIN,pg_sql('INSERT INTO workboard_pg_preview.workspaces VALUES(?,?)',(workspace,'same'))+';')
        for principal,role in ((owner,'owner'),(worker,'member')):
            fixture.sql(ADMIN,pg_sql('INSERT INTO workboard_pg_preview.memberships VALUES(?,?,?,1,1)',(workspace,principal,role))+';')
        payload={'port':fixture.port,'root':str(root),'instance':instance,'runtime':fixture.passwords[RUNTIME],
                 'owner_secret':base64.urlsafe_b64encode(owner_bytes).decode().rstrip('='),'worker_secret':base64.urlsafe_b64encode(worker_bytes).decode().rstrip('='),'workspace':workspace}
        run_child(binary,fixture,payload,'valid')
        fixture.stop();fixture.start_server(expired=True)
        result=openssl(tool,root,'s_client','-starttls','postgres','-connect',f'{HOST}:{fixture.port}',
                       '-servername',NAME,'-verify_hostname',NAME,'-verify_return_error','-CAfile',root/'ca.pem',check=False,input_data='')
        require(result.returncode!=0 and ('certificate has expired' in result.stderr or 'verify error:num=10' in result.stderr),
                'actual expired server leaf fails strict certificate verification')
        run_child(binary,fixture,payload,'expired')
        fixture.stop();fixture.start_server();run_child(binary,fixture,payload,'reopened')
    finally:
        fixture.stop();shutil.rmtree(root)
    print('PASS: disposable verified-TLS fixture and confirmed teardown',flush=True)


if __name__=='__main__':main()
