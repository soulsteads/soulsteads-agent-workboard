#!/usr/bin/env python3
"""Disposable generic lifecycle reference on v4 SQLite/PG schemas, not a backend."""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from dataclasses import dataclass
import hashlib
import json
import os
from pathlib import Path
import queue
import re
import secrets
import shutil
import socket
import sqlite3
import subprocess
import tempfile
import threading
import uuid


# Cluster lifecycle follows the isolated, SCRAM-only fixture in
# nullbog/soulsteads-test-plan#3 (b23a03c5). No user-supplied DSN/PGDATA.
HOST = "127.0.0.1"
ADMIN = "fixture_admin"
RUNTIME = "workboard_runtime"
DB = "workboard_contract"
RESTORED = "workboard_restored"
SCHEMA = "workboard_fixture"
TOOLS = ("initdb", "pg_ctl", "postgres", "psql", "pg_dump", "pg_restore")
ROOT = Path(__file__).resolve().parents[1]
TABLES = ("principals", "workspaces", "memberships", "items", "project_catalog", "work_items",
          "work_claims", "work_submissions", "work_approvals", "work_history")
NULL = "__fixture_sql_null__"


class Refused(Exception):
    """Expected synthetic boundary refusal."""


def require(condition, label):
    if not condition:
        raise RuntimeError("FAIL: " + label)
    print("PASS: " + label, flush=True)


def sql_literal(value):
    # Only fixture-owned bounded values are accepted; no request/user SQL.
    if value is None:
        return "NULL"
    if isinstance(value, int):
        return str(value)
    if isinstance(value, bytes):
        return "decode('" + value.hex() + "','hex')"
    if not isinstance(value, str) or any(ord(c) < 32 for c in value):
        raise ValueError("unexpected fixture SQL value")
    return "'" + value.replace("'", "''") + "'"


def pg_sql(statement, params):
    parts = statement.split("?")
    if len(parts) != len(params) + 1:
        raise ValueError("fixture placeholder mismatch")
    return "".join(part + sql_literal(value) for part, value in zip(parts, params)) + parts[-1]


def normalized(value):
    if value is None:
        return None
    if isinstance(value, bytes):
        return "\\x" + value.hex()
    return str(value)


def schemas():
    # Execute the actual current v4 schema text on the SQLite reference.
    # PostgreSQL uses only the mechanical type/typeof portability adaptation.
    paths = [(ROOT / "src/workspace_preview.rs", "SCHEMA"),
             (ROOT / "src/workspace_preview/project.rs", "PROJECT_SCHEMA"),
             (ROOT / "src/workspace_preview/domain.rs", "DOMAIN_SCHEMA")]
    parts = []
    for path, name in paths:
        match = re.search(rf'const {name}: &str = "(.*?)";', path.read_text(), re.S)
        if not match:
            raise RuntimeError("could not locate exact pilot schema")
        parts.append(match[1])
    sqlite = "\n".join(parts)
    pg = re.sub(r"typeof\(\w+\)='integer' AND ", "", sqlite)
    pg = re.sub(r"\bBLOB\b", "bytea", pg)
    pg = re.sub(r"\bINTEGER\b", "bigint", pg)
    return sqlite, pg


class SQLiteTransaction:
    def __init__(self, db):
        self.db = db

    def query(self, sql, params=()):
        return [tuple(normalized(v) for v in row) for row in self.db.execute(sql, params).fetchall()]


class SQLiteFixture:
    def __init__(self, root, schema):
        self.path = root / "reference.sqlite3"
        self.race_gate = None
        self.race_clients = []
        descriptor = os.open(self.path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
        os.close(descriptor)
        db = sqlite3.connect(self.path)
        try:
            db.execute("PRAGMA foreign_keys=ON")
            db.executescript(schema)
            db.commit()
        finally:
            db.close()

    @contextmanager
    def transaction(self, workspace=None, write=False, control=False):
        db = sqlite3.connect(self.path, timeout=5, isolation_level=None)
        try:
            db.execute("PRAGMA foreign_keys=ON")
            db.execute("PRAGMA synchronous=FULL")
            if write and self.race_gate is not None:
                self.race_clients.append((threading.get_ident(), id(db)))
                self.race_gate.wait(timeout=5)
            db.execute("BEGIN IMMEDIATE" if write else "BEGIN")
            try:
                yield SQLiteTransaction(db)
                db.execute("COMMIT")
            except BaseException:
                db.execute("ROLLBACK")
                raise
        finally:
            db.close()

    def fk_refused(self, statement, params):
        try:
            with self.transaction(write=True) as tx:
                tx.query(statement, params)
        except sqlite3.IntegrityError as error:
            return error.sqlite_errorname == "SQLITE_CONSTRAINT_FOREIGNKEY"
        return False


class PgSession:
    """One temporary psql client; bounded wait, no SQL in errors."""

    def __init__(self, fixture, role, database):
        self.stderr = tempfile.TemporaryFile(dir=fixture.root)
        env = dict(fixture.env)
        env["PGPASSWORD"] = fixture.passwords[role]
        self.process = subprocess.Popen(
            [str(fixture.bin / "psql"), "-X", "-q", "-A", "-t", "-F", "\t",
             "--set", "ON_ERROR_STOP=1", "--set", "VERBOSITY=terse",
             *fixture.conn(role, database)],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.stderr,
            text=True, encoding="utf-8", env=env, bufsize=1,
        )
        self.lines = queue.Queue()

        def drain():
            for line in self.process.stdout:
                self.lines.put(line.rstrip("\n"))
            self.lines.put(None)

        self.reader = threading.Thread(target=drain, daemon=True)
        self.reader.start()
        try:
            self.query("SET standard_conforming_strings=on")
            self.command("\\pset null " + NULL)
        except BaseException:
            self.close()
            raise

    def command(self, sql):
        marker = "__fixture_end_" + secrets.token_hex(12)
        if self.process.poll() is not None:
            raise RuntimeError("psql client exited")
        self.process.stdin.write(sql + "\n\\echo " + marker + "\n")
        self.process.stdin.flush()
        rows = []
        while True:
            try:
                line = self.lines.get(timeout=12)
            except queue.Empty as error:
                raise RuntimeError("psql fixture result timed out") from error
            if line == marker:
                return rows
            if line is None:
                raise RuntimeError("psql client refused a fixture statement")
            rows.append(tuple(None if v == NULL else v for v in line.split("\t")))

    def query(self, sql, params=()):
        return self.command(pg_sql(sql, params).rstrip(";") + ";")

    def close(self):
        if self.process.poll() is None:
            try:
                self.process.stdin.write("\\q\n")
                self.process.stdin.flush()
                self.process.wait(timeout=5)
            except (BrokenPipeError, subprocess.TimeoutExpired):
                self.process.kill()
                self.process.wait(timeout=5)
        self.process.stdin.close()
        self.process.stdout.close()
        self.reader.join(timeout=1)
        self.stderr.close()


class PostgresFixture:
    def __init__(self, bin_dir, share_dir, root):
        self.bin = bin_dir
        self.share = share_dir
        self.root = root
        self.data = root / "pgdata"
        with socket.socket() as sock:
            sock.bind((HOST, 0))
            self.port = sock.getsockname()[1]
        self.passwords = {role: secrets.token_hex(24) for role in (ADMIN, RUNTIME)}
        self.env = {"PATH": "/usr/bin:/bin", "HOME": str(root), "LANG": "C", "LC_ALL": "C",
                    "PGCONNECT_TIMEOUT": "5"}
        self.start_attempted = False
        self.database = DB
        self.race_gate = None
        self.race_clients = []

    def run(self, tool, *args, role=None, sql=None, check=True, timeout=60):
        env = dict(self.env)
        if role is not None:
            env["PGPASSWORD"] = self.passwords[role]
        result = subprocess.run([str(self.bin / tool), *map(str, args)], input=sql, text=True,
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                                timeout=timeout, check=False)
        if check and result.returncode:
            raise RuntimeError(f"{tool} failed (exit {result.returncode})")
        return result

    def conn(self, role, database):
        return ("--host", HOST, "--port", str(self.port), "--username", role, "--dbname", database, "--no-password")

    def sql(self, role, statement, database=None, check=True):
        result = self.run("psql", "-X", "-A", "-q", "-t", "--set", "ON_ERROR_STOP=1",
                          *self.conn(role, database or self.database), role=role,
                          sql="\\set VERBOSITY verbose\nSET search_path=pg_catalog;\n"+statement,
                          check=check)
        return result.stdout.strip() if check else result

    def start(self):
        password = self.root / "init-password"
        password.write_text(self.passwords[ADMIN] + "\n", encoding="ascii")
        password.chmod(0o600)
        args = ["--pgdata", self.data, "--username", ADMIN,
                "--auth-host=scram-sha-256", "--auth-local=reject",
                "--pwfile", password, "--no-locale", "--encoding=UTF8"]
        if self.share:
            args.extend(["-L", self.share])
        try:
            self.run("initdb", *args)
        finally:
            password.unlink(missing_ok=True)
        self.start_server()

    def start_server(self):
        self.start_attempted = True
        self.run("pg_ctl", "-D", self.data, "-l", self.root / "postgres.log",
                 "-w", "-t", 15, "-o", f"-h {HOST} -p {self.port} -k '' -c max_connections=12", "start")
        require(Path(self.sql(ADMIN, "SHOW data_directory;", "postgres")).resolve() == self.data.resolve(),
                "fresh isolated PostgreSQL cluster identity")
        require(self.sql(ADMIN, "SHOW listen_addresses;", "postgres") == HOST,
                "PostgreSQL binds literal loopback only")
        require(self.sql(ADMIN, "SHOW password_encryption;", "postgres") == "scram-sha-256",
                "SCRAM-only fixture authentication")
        print("PostgreSQL " + self.sql(ADMIN, "SHOW server_version;", "postgres"), flush=True)

    def stop(self):
        if self.start_attempted:
            status = self.run("pg_ctl", "-D", self.data, "status", check=False)
            if status.returncode == 0:
                self.run("pg_ctl", "-D", self.data, "-w", "-t", 15, "stop", "-m", "fast")
                status = self.run("pg_ctl", "-D", self.data, "status", check=False)
            if status.returncode != 3:
                raise RuntimeError("fixture server stop not confirmed; directory retained")
            self.start_attempted = False

    def bootstrap(self, schema):
        self.sql(ADMIN, f"CREATE DATABASE {DB};", "postgres")
        self.sql(ADMIN, f"REVOKE ALL ON DATABASE {DB} FROM PUBLIC;"
                 f"CREATE ROLE {RUNTIME} LOGIN NOSUPERUSER NOCREATEROLE NOCREATEDB "
                 f"NOREPLICATION NOINHERIT PASSWORD '{self.passwords[RUNTIME]}';"
                 f"GRANT CONNECT ON DATABASE {DB} TO {RUNTIME};"
                 f"CREATE SCHEMA {SCHEMA} AUTHORIZATION {ADMIN};"
                 f"REVOKE ALL ON SCHEMA {SCHEMA} FROM PUBLIC;"
                 f"CREATE SCHEMA sibling_fixture AUTHORIZATION {ADMIN};"
                 "CREATE TABLE sibling_fixture.private_item(id text PRIMARY KEY);"
                 "INSERT INTO sibling_fixture.private_item VALUES('unrelated sentinel');"
                 "REVOKE ALL ON SCHEMA sibling_fixture FROM PUBLIC;"
                 f"SET search_path={SCHEMA},pg_catalog;\n" + schema +
                 f"GRANT USAGE ON SCHEMA {SCHEMA} TO {RUNTIME};"
                 f"GRANT SELECT ON {SCHEMA}.principals,{SCHEMA}.workspaces,{SCHEMA}.memberships TO {RUNTIME};"
                 f"GRANT SELECT,INSERT ON {SCHEMA}.project_catalog,{SCHEMA}.work_items TO {RUNTIME};"
                 f"GRANT UPDATE(issued_count) ON {SCHEMA}.project_catalog TO {RUNTIME};"
                 f"GRANT UPDATE(state,revision) ON {SCHEMA}.work_items TO {RUNTIME};"
                 f"GRANT SELECT,INSERT,UPDATE,DELETE ON {SCHEMA}.work_claims TO {RUNTIME};"
                 f"GRANT SELECT,INSERT ON {SCHEMA}.work_submissions,{SCHEMA}.work_approvals,{SCHEMA}.work_history TO {RUNTIME};")
        self.check_role()

    def check_role(self):
        require(self.sql(RUNTIME, "SELECT NOT rolsuper AND NOT rolcreatedb AND NOT rolcreaterole AND NOT rolreplication FROM pg_roles WHERE rolname=current_user;") == "t",
                "Workboard runtime is limited non-superuser")
        require(self.sql(RUNTIME, f"SELECT pg_get_userbyid(nspowner)<>current_user AND NOT has_schema_privilege(current_user,'{SCHEMA}','CREATE') FROM pg_namespace WHERE nspname='{SCHEMA}';") == "t",
                "runtime is not schema owner and cannot create objects")
        for query, label in [
            ("SELECT * FROM sibling_fixture.private_item;", "sibling schema read denied"),
            ("DELETE FROM sibling_fixture.private_item;", "sibling schema write denied"),
            (f"UPDATE {SCHEMA}.memberships SET active=1;", "runtime cannot change membership"),
            (f"DELETE FROM {SCHEMA}.work_history;", "runtime cannot delete history")
        ]:
            result = self.sql(RUNTIME, query, check=False)
            require(result.returncode != 0 and "42501" in result.stderr, label)

    @contextmanager
    def transaction(self, workspace=None, write=False, control=False):
        session = PgSession(self, ADMIN if control else RUNTIME, self.database)
        try:
            if write and self.race_gate is not None:
                pid, = one(session.query("SELECT pg_backend_pid()"))
                self.race_clients.append(pid)
                self.race_gate.wait(timeout=5)
            session.query("BEGIN" if write else "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")
            session.query(f"SET LOCAL search_path=pg_catalog,{SCHEMA}")
            session.query("SET LOCAL statement_timeout='8s'")
            session.query("SET LOCAL lock_timeout='8s'")
            if write and workspace is not None:
                # Same trusted application lock for each workspace mutation,
                # including host membership changes. Read Committed observes
                # fresh rows after waiting; revision CAS still required.
                session.query("SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended(?,0))", (workspace,))
            try:
                yield session
                session.query("COMMIT")
            except BaseException:
                if session.process.poll() is None:
                    try:
                        session.query("ROLLBACK")
                    except RuntimeError:
                        pass
                raise
        finally:
            session.close()

    def fk_refused(self, statement, params):
        # Fixed synthetic statements, actual engine-specific FK SQLSTATE.
        result = self.sql(RUNTIME, f"SET search_path=pg_catalog,{SCHEMA};\n" + pg_sql(statement, params) + ";",
                          check=False)
        return result.returncode != 0 and "23503" in result.stderr

    def restore(self):
        dump = self.root / "workboard.dump"
        self.run("pg_dump", "--format=custom", "--file", dump, *self.conn(ADMIN, DB), role=ADMIN)
        self.sql(ADMIN, f"CREATE DATABASE {RESTORED};", "postgres")
        self.sql(ADMIN, f"REVOKE ALL ON DATABASE {RESTORED} FROM PUBLIC; GRANT CONNECT ON DATABASE {RESTORED} TO {RUNTIME};", RESTORED)
        self.run("pg_restore", "--exit-on-error", *self.conn(ADMIN, RESTORED), dump, role=ADMIN)
        self.database = RESTORED
        self.check_role()


@dataclass(frozen=True)
class Scope:
    workspace: str
    principal: str
    revision: int


@dataclass(frozen=True)
class Claim:
    workspace: str
    item: str
    generation: str
    revision: int
    expires: int


def one(rows):
    if len(rows) != 1:
        raise Refused
    return rows[0]


def value(text):
    if not text or len(text.encode()) > 256 or text.strip() != text or any(ord(c) < 32 or ord(c) == 127 for c in text):
        raise Refused
    return text


def opaque(label):
    # Deterministic fixture UUIDs preserve the v3 opaque identifier shape.
    # This is host setup, never a user-selected identity or admission API.
    try:
        parsed = uuid.UUID(label)
        if str(parsed) != label or parsed.version != 4:
            raise ValueError("not canonical v4")
        return str(parsed)
    except ValueError:
        return str(uuid.UUID(bytes=hashlib.sha256(("workboard-fixture:" + label).encode()).digest()[:16], version=4))


def credential(principal):
    # Synthetic fixture digest only; no user credential or login.
    return hashlib.sha256(("fixture:" + principal).encode()).digest()


def authorize(tx, scope, action="write"):
    role, = one(tx.query(
        "SELECT m.role FROM memberships m JOIN principals p ON p.id=m.principal_id "
        "WHERE m.workspace_id=? AND m.principal_id=? AND m.active=1 AND m.revision=? AND p.credential_digest=?",
        (scope.workspace, scope.principal, scope.revision, credential(scope.principal))))
    if not (role == "owner" or (role == "member" and action in ("read", "write")) or (role == "viewer" and action == "read")):
        raise Refused


def member_current(tx, workspace, principal, revision):
    return bool(tx.query("SELECT principal_id FROM memberships WHERE workspace_id=? AND principal_id=? "
                         "AND revision=? AND active=1 AND role IN ('owner','member')",
                         (workspace, principal, revision)))


def item_row(tx, workspace, item):
    return one(tx.query("SELECT i.id,i.project,i.issue_key,i.title,i.state,i.revision,s.id FROM work_items i "
                        "LEFT JOIN work_submissions s ON s.workspace_id=i.workspace_id AND s.item_id=i.id "
                        "WHERE i.workspace_id=? AND i.id=?", (workspace, item)))


def event(tx, scope, item, revision, name):
    tx.query("INSERT INTO work_history VALUES(?,?,?,?,?,?)",
             (scope.workspace, item, revision, scope.principal, scope.revision, name))


def advance(tx, scope, item, expected, state, name):
    next_revision = expected + 1
    one(tx.query("UPDATE work_items SET state=?,revision=? WHERE workspace_id=? AND id=? AND revision=? RETURNING revision",
                 (state, next_revision, scope.workspace, item, expected)))
    event(tx, scope, item, next_revision, name)
    return next_revision


def expires_at(at, seconds):
    if not 1 <= seconds <= 3600:
        raise Refused
    return at + seconds


def check_claim(tx, scope, claim, at):
    if claim.workspace != scope.workspace or claim.expires <= at:
        raise Refused
    row = item_row(tx, scope.workspace, claim.item)
    if row[4] != "claimed" or int(row[5]) != claim.revision:
        raise Refused
    one(tx.query("SELECT generation FROM work_claims WHERE workspace_id=? AND item_id=? AND principal_id=? "
                 "AND membership_revision=? AND generation=? AND expires_at=? AND expires_at>?",
                 (scope.workspace, claim.item, scope.principal, scope.revision, claim.generation, claim.expires, at)))


class Domain:
    """Source-mapped reference transitions, shared by the two actual engines."""

    def __init__(self, backend):
        self.backend = backend

    def seed(self):
        with self.backend.transaction(write=True, control=True) as tx:
            for principal, kind in (("owner-a", "human"), ("owner-b", "human"),
                                    ("worker-a", "agent"), ("worker-b", "agent"), ("other", "agent"),
                                    ("reviewer", "human")):
                tx.query("INSERT INTO principals VALUES(?,?,?,?)", (opaque(principal), kind, "Same", credential(opaque(principal))))
            for workspace, owner in (("A", "owner-a"), ("B", "owner-b")):
                tx.query("INSERT INTO workspaces VALUES(?,?)", (opaque(workspace), "Same"))
                tx.query("INSERT INTO memberships VALUES(?,?,?,1,1)", (opaque(workspace), opaque(owner), "owner"))

    def scope(self, workspace, principal):
        workspace, principal = opaque(workspace), opaque(principal)
        with self.backend.transaction() as tx:
            revision, = one(tx.query("SELECT revision FROM memberships WHERE workspace_id=? AND principal_id=? AND active=1",
                                     (workspace, principal)))
            scope = Scope(workspace, principal, int(revision))
            authorize(tx, scope, "read")
            return scope

    def share(self, scope, principal, role):
        principal = opaque(principal)
        with self.backend.transaction(scope.workspace, write=True, control=True) as tx:
            authorize(tx, scope, "manage")
            if scope.principal == principal or role not in ("member", "viewer"):
                raise Refused
            one(tx.query("SELECT id FROM principals WHERE id=?", (principal,)))
            one(tx.query("INSERT INTO memberships VALUES(?,?,?,1,1) ON CONFLICT(workspace_id,principal_id) DO UPDATE "
                         "SET role=excluded.role,active=1,revision=memberships.revision+1 "
                         "WHERE memberships.role!='owner' RETURNING revision", (scope.workspace, principal, role)))

    def revoke(self, scope, principal):
        principal = opaque(principal)
        with self.backend.transaction(scope.workspace, write=True, control=True) as tx:
            authorize(tx, scope, "manage")
            if scope.principal == principal:
                raise Refused
            one(tx.query("UPDATE memberships SET active=0,revision=revision+1 WHERE workspace_id=? AND principal_id=? "
                         "AND role!='owner' AND active=1 RETURNING revision", (scope.workspace, principal)))

    def create(self, scope, project, key, title, item):
        item = opaque(item)
        with self.backend.transaction(scope.workspace, write=True) as tx:
            authorize(tx, scope)
            one(tx.query("INSERT INTO work_items(workspace_id,id,project,issue_key,title,state,revision) VALUES(?,?,?,?,?,'ready',1) ON CONFLICT(workspace_id,project,issue_key) "
                         "DO NOTHING RETURNING id", (scope.workspace, item, value(project), value(key), value(title))))
            event(tx, scope, item, 1, "created")
            return item

    def read(self, scope, item):
        with self.backend.transaction() as tx:
            authorize(tx, scope, "read")
            return item_row(tx, scope.workspace, item)

    def list(self, scope):
        with self.backend.transaction() as tx:
            authorize(tx, scope, "read")
            return tx.query("SELECT id,project,issue_key,title,state,revision FROM work_items WHERE workspace_id=? ORDER BY id",
                            (scope.workspace,))

    def claim(self, scope, item, expected, seconds, at):
        with self.backend.transaction(scope.workspace, write=True) as tx:
            authorize(tx, scope)
            one(tx.query("SELECT id FROM principals WHERE id=? AND kind='agent'", (scope.principal,)))
            expires = expires_at(at, seconds)
            row = item_row(tx, scope.workspace, item)
            if int(row[5]) != expected:
                raise Refused
            if row[4] == "claimed":
                worker, generation, until = one(tx.query(
                    "SELECT principal_id,membership_revision,expires_at FROM work_claims WHERE workspace_id=? AND item_id=?",
                    (scope.workspace, item)))
                if int(until) > at and member_current(tx, scope.workspace, worker, int(generation)):
                    raise Refused
                tx.query("DELETE FROM work_claims WHERE workspace_id=? AND item_id=?", (scope.workspace, item))
            elif row[4] != "ready":
                raise Refused
            generation = str(uuid.uuid4())
            revision = advance(tx, scope, item, expected, "claimed", "claimed")
            tx.query("INSERT INTO work_claims VALUES(?,?,?,?,?,?)",
                     (scope.workspace, item, scope.principal, scope.revision, generation, expires))
            return Claim(scope.workspace, item, generation, revision, expires)

    def renew(self, scope, claim, seconds, at):
        with self.backend.transaction(scope.workspace, write=True) as tx:
            authorize(tx, scope)
            check_claim(tx, scope, claim, at)
            expires = expires_at(at, seconds)
            revision = advance(tx, scope, claim.item, claim.revision, "claimed", "renewed")
            tx.query("UPDATE work_claims SET expires_at=? WHERE workspace_id=? AND item_id=?",
                     (expires, scope.workspace, claim.item))
            return Claim(scope.workspace, claim.item, claim.generation, revision, expires)

    def submit(self, scope, claim, summary, evidence, submission, at):
        submission = opaque(submission)
        with self.backend.transaction(scope.workspace, write=True) as tx:
            authorize(tx, scope)
            check_claim(tx, scope, claim, at)
            value(summary)
            if not 1 <= len(evidence) <= 64:
                raise Refused
            for proof in evidence:
                value(proof["reference"])
                value(proof["summary"])
            revision = advance(tx, scope, claim.item, claim.revision, "in_review", "submitted")
            tx.query("INSERT INTO work_submissions VALUES(?,?,?,?,?,?,?,?)",
                     (scope.workspace, claim.item, submission, scope.principal, scope.revision, revision,
                      summary, json.dumps(evidence, ensure_ascii=False, separators=(",", ":"))))
            tx.query("DELETE FROM work_claims WHERE workspace_id=? AND item_id=?", (scope.workspace, claim.item))
            return submission

    def approve(self, scope, item, submission, expected, note):
        submission = opaque(submission)
        with self.backend.transaction(scope.workspace, write=True) as tx:
            authorize(tx, scope)
            row = item_row(tx, scope.workspace, item)
            if int(row[5]) != expected or row[4] != "in_review":
                raise Refused
            worker, member_revision, submitted_revision = one(tx.query(
                "SELECT principal_id,membership_revision,revision FROM work_submissions WHERE workspace_id=? AND item_id=? AND id=?",
                (scope.workspace, item, submission)))
            if int(submitted_revision) != expected or worker == scope.principal or not member_current(
                tx, scope.workspace, worker, int(member_revision)
            ):
                raise Refused
            revision = advance(tx, scope, item, expected, "approved", "approved")
            tx.query("INSERT INTO work_approvals VALUES(?,?,?,?,?,?,?)",
                     (scope.workspace, item, submission, scope.principal, scope.revision, revision, value(note)))

    def check_retained_claim(self, scope, claim, at):
        # Internal read-only check on the original in-process fixture
        # handle. Do not reconstruct a lost lease or expose its generation.
        with self.backend.transaction() as tx:
            authorize(tx, scope)
            check_claim(tx, scope, claim, at)

    def history(self, scope, item):
        with self.backend.transaction() as tx:
            authorize(tx, scope, "read")
            item_row(tx, scope.workspace, item)
            return tx.query("SELECT revision,principal_id,membership_revision,event FROM work_history "
                            "WHERE workspace_id=? AND item_id=? ORDER BY revision", (scope.workspace, item))

    def submission(self, scope, item, submission):
        submission = opaque(submission)
        with self.backend.transaction() as tx:
            authorize(tx, scope, "read")
            return one(tx.query("SELECT id,principal_id,membership_revision,revision,summary,evidence FROM work_submissions "
                                "WHERE workspace_id=? AND item_id=? AND id=?", (scope.workspace, item, submission)))

    def approval(self, scope, item, submission):
        submission = opaque(submission)
        with self.backend.transaction() as tx:
            authorize(tx, scope, "read")
            return one(tx.query("SELECT submission_id,reviewer_id,membership_revision,revision,note FROM work_approvals "
                                "WHERE workspace_id=? AND item_id=? AND submission_id=?", (scope.workspace, item, submission)))

    def snapshot(self):
        with self.backend.transaction(control=True) as tx:
            return tuple(tx.query(f"SELECT * FROM {table} ORDER BY 1,2,3" if table not in ("workspaces",)
                                  else f"SELECT * FROM {table} ORDER BY 1") for table in TABLES)


PROOF = [{"reference": "fixture/result", "summary": "Actual disposable proof"}]


def denied(operation, label):
    try:
        operation()
    except Refused:
        require(True, label)
        return
    raise RuntimeError("FAIL: " + label)


def exercise(domain, label):
    print("Exercise " + label, flush=True)
    domain.seed()
    a, b = domain.scope("A", "owner-a"), domain.scope("B", "owner-b")
    domain.share(a, "worker-a", "member")
    domain.share(a, "worker-b", "member")
    domain.share(b, "other", "member")
    domain.share(a, "reviewer", "viewer")
    w, other, viewer = domain.scope("A", "worker-a"), domain.scope("B", "other"), domain.scope("A", "reviewer")
    item = domain.create(a, "Team", "ISSUE-1", "Same task", "main-a")
    foreign = domain.create(b, "Team", "ISSUE-1", "Same task", "main-b")
    require(domain.backend.fk_refused("INSERT INTO work_claims VALUES(?,?,?,?,?,?)",
                (b.workspace,item,opaque("other"),1,str(uuid.uuid4()),900)),
            "database composite FK refuses foreign issue claim")
    require(domain.backend.fk_refused("INSERT INTO work_history VALUES(?,?,?,?,?,?)",
                (a.workspace,item,99,opaque("other"),1,"claimed")),
            "database composite FK refuses foreign history actor")
    denied(lambda: domain.create(a,"Team","ISSUE-1","duplicate","extra"), "same-scope duplicate refused")
    require(domain.list(a)[0][1:4] == domain.list(b)[0][1:4], "same-name distinct-workspace positive controls")
    denied(lambda: domain.read(a, foreign), "foreign item lookup denied")
    denied(lambda: domain.history(b, item), "foreign history denied")
    denied(lambda: domain.claim(a,item,1,60,100), "human cannot claim")
    denied(lambda: domain.claim(other,item,1,60,100), "foreign agent cannot claim")
    denied(lambda: domain.claim(viewer,item,1,60,100), "viewer cannot claim")
    require(domain.read(viewer,item)[4] == "ready", "viewer can read own workspace")
    claim=domain.claim(w,item,1,60,100)
    require(claim.revision==2, "exact claim revision 2")
    denied(lambda: domain.claim(w,item,2,60,100), "active lease exclusive")
    denied(lambda: domain.renew(other,claim,60,101), "foreign claim renewal denied")
    renewed=domain.renew(w,claim,90,101)
    require(renewed.revision==3 and renewed.generation==claim.generation, "renew advances revision not lease generation")
    denied(lambda: domain.renew(w,claim,60,102), "stale renewal refused")
    denied(lambda: domain.submit(w,claim,"old",PROOF,"stale",102), "stale submission refused")
    denied(lambda: domain.submit(w,renewed,"empty",[],"empty",102), "empty evidence refused")
    require(domain.read(w,item)[5]=="3", "failed submission leaves revision unchanged")
    submission=domain.submit(w,renewed,"Work complete",PROOF,"submission-main",102)
    require(domain.backend.fk_refused("INSERT INTO work_approvals VALUES(?,?,?,?,?,?,?)",
                (b.workspace,item,submission,b.principal,b.revision,5,"foreign approval")),
            "database composite FK refuses foreign submission approval")
    require(domain.read(viewer,item)[4:]==("in_review","4",submission), "exact submitted state and revision")
    require(json.loads(domain.submission(viewer,item,submission)[5])==PROOF, "evidence retained exact")
    denied(lambda: domain.submission(b,item,submission), "foreign evidence denied")
    denied(lambda: domain.approve(w,item,submission,4,"self"), "self review refused")
    denied(lambda: domain.approve(viewer,item,submission,4,"viewer"), "viewer review refused")
    domain.share(a,"reviewer","member")
    old_reviewer=domain.scope("A","reviewer")
    denied(lambda: domain.approve(old_reviewer,item,"wrong",4,"wrong id"), "wrong submission refused")
    denied(lambda: domain.approve(old_reviewer,item,submission,3,"old revision"), "old revision refused")
    domain.revoke(a,"reviewer")
    domain.share(a,"reviewer","member")
    reviewer=domain.scope("A","reviewer")
    denied(lambda: domain.approve(old_reviewer,item,submission,4,"queued stale"), "stale queued reviewer denied after regrant")
    domain.approve(reviewer,item,submission,4,"Independent review")
    denied(lambda: domain.approve(a,item,submission,4,"repeat"), "repeat approval refused")
    denied(lambda: domain.approval(b,item,submission), "foreign approval denied")
    main_history=domain.history(a,item)
    require([row[3] for row in main_history]==["created","claimed","renewed","submitted","approved"]
            and [row[0] for row in main_history]==["1","2","3","4","5"], "ordered exact main history")
    require(main_history[-1][2]==str(reviewer.revision), "review records fresh membership generation")
    require(len(domain.history(b,foreign))==1, "foreign issue history unchanged")
    main=(domain.read(a,item),domain.submission(a,item,submission),domain.approval(a,item,submission),main_history)

    # Inject an explicit abort after an item CAS and event insert; both must roll back.
    rollback=domain.create(a,"Team","ROLLBACK","Abort","rollback")
    try:
        with domain.backend.transaction(a.workspace,write=True) as tx:
            authorize(tx,a)
            advance(tx,a,rollback,1,"claimed","claimed")
            raise Refused
    except Refused:
        pass
    require(domain.read(a,rollback)[4:6]==("ready","1") and len(domain.history(a,rollback))==1,
            "transaction abort preserves item and history")

    race=domain.create(a,"Team","RACE","Race","race")
    scopes=[domain.scope("A","worker-a"), domain.scope("A","worker-b")]
    barrier=threading.Barrier(2)
    def compete(scope):
        barrier.wait(timeout=5)
        try:
            return scope, domain.claim(scope,race,1,120,200)
        except Refused:
            return scope,None
    # Both actual clients must be opened before either starts the claim
    # transaction. PostgreSQL records separate backend PIDs; SQLite records
    # separate live connections/threads. Then both compete for one revision.
    domain.backend.race_gate = threading.Barrier(2)
    domain.backend.race_clients = []
    try:
        with ThreadPoolExecutor(max_workers=2) as workers:
            results=list(workers.map(compete,scopes))
    finally:
        domain.backend.race_gate = None
    require(len(set(domain.backend.race_clients))==2,"two actual distinct clients overlap before claim transaction")
    winners=[(s,c) for s,c in results if c is not None]
    require(len(winners)==1, "two independent concurrent clients one claim winner")
    old, held=winners[0]
    loser=next(s for s,c in results if c is None)
    denied(lambda: domain.claim(loser,race,2,60,201), "live claim excludes losing client")
    domain.revoke(a,old.principal)
    domain.share(a,old.principal,"member")
    fresh=domain.scope("A",old.principal)
    denied(lambda: domain.renew(old,held,60,201), "revoked generation denied")
    denied(lambda: domain.renew(fresh,held,60,201), "fresh membership cannot revive old lease")
    denied(lambda: domain.submit(fresh,held,"stale",PROOF,"stale-race",201), "stale lease submission denied")
    replacement=domain.claim(loser,race,2,60,201)
    require(replacement.revision==3 and replacement.generation!=held.generation, "replacement uses new lease generation")
    domain.submit(loser,replacement,"New proof",PROOF,"race-submission",202)
    domain.revoke(a,loser.principal)
    domain.share(a,loser.principal,"member")
    denied(lambda: domain.approve(a,race,"race-submission",4,"stale worker"), "stale worker submission remains held")
    race_history=domain.history(a,race)
    require(domain.read(a,race)[4:6]==("in_review","4") and [r[3] for r in race_history]==
            ["created","claimed","claimed","submitted"], "held submission and exact race history")
    # Normalize the nondeterministic winning agent only for backend comparison.
    race_normalized=tuple((r[0], "winner" if r[1]==old.principal else "loser" if r[1]==loser.principal else r[1], r[2], r[3])
                          for r in race_history)

    expiry=domain.create(a,"Team","EXPIRY","Expiry","expiry")
    active=domain.scope("A","worker-a")
    expired=domain.claim(active,expiry,1,1,300)
    denied(lambda: domain.renew(active,expired,60,302), "expired lease renewal refused")
    denied(lambda: domain.submit(active,expired,"late",PROOF,"late",302), "expired lease submission refused")
    denied(lambda: domain.claim(active,expiry,1,60,302), "expired lease still requires current revision")
    new=domain.claim(active,expiry,2,60,302)
    require(new.generation!=expired.generation,"expired claim replaced with new generation")
    new=domain.renew(active,new,60,303)
    domain.submit(active,new,"Current",PROOF,"expiry-submission",304)
    require(domain.read(a,expiry)[4:6]==("in_review","5"),"expired replacement exact lifecycle")
    retained_item=domain.create(a,"Team","RETAINED","Retained lease","retained")
    retained=domain.claim(active,retained_item,1,600,400)
    domain.check_retained_claim(active,retained,401)
    require(domain.read(a,retained_item)[4:6]==("claimed","2"), "active lease retained for restart/restore evidence")
    return (main,race_normalized,domain.read(a,expiry)[4:6],[(r[0],r[3]) for r in domain.history(a,expiry)]), a,b,old_reviewer,reviewer,old,fresh,held,race,item,foreign,active,retained


def restart_restore_checks(domain, context):
    _,a,b,old_reviewer,reviewer,old,fresh,held,race,item,foreign,active,retained=context
    domain.check_retained_claim(active,retained,401)
    require(domain.read(active,retained.item)[4:6]==("claimed","2"),"original exact active lease generation retained after reopen/restore")
    denied(lambda: domain.read(old_reviewer,item),"old reviewer scope denied after reopen/restore")
    require(domain.read(reviewer,item)[4:6]==("approved","5"),"fresh reviewer sees exact approved state")
    denied(lambda: domain.renew(old,held,60,205),"old lease scope denied after reopen/restore")
    denied(lambda: domain.renew(fresh,held,60,205),"fresh scope cannot revive old lease after reopen/restore")
    denied(lambda: domain.approve(a,race,"race-submission",4,"stale worker"),"stale worker still held after reopen/restore")
    require(domain.read(b,foreign)[4:6]==("ready","1"),"foreign workspace unchanged after reopen/restore")


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--bin-dir",required=True,type=Path,help="trusted PostgreSQL binaries")
    parser.add_argument("--share-dir",type=Path,help="matching trusted PostgreSQL share directory")
    parser.add_argument("--confirm-disposable-fixture",action="store_true",required=True)
    args=parser.parse_args()
    if os.geteuid()==0:
        parser.error("run as ordinary user, never root")
    bin_dir=args.bin_dir.resolve(strict=True)
    share=args.share_dir.resolve(strict=True) if args.share_dir else None
    if any(not (bin_dir/tool).is_file() or not os.access(bin_dir/tool,os.X_OK) for tool in TOOLS):
        parser.error("required PostgreSQL executables unavailable")
    os.umask(0o077)
    directory=Path(tempfile.mkdtemp(prefix="workboard-pg-parity-")).resolve()
    postgres=PostgresFixture(bin_dir,share,directory)
    try:
        sqlite_schema,pg_schema=schemas()
        reference=Domain(SQLiteFixture(directory,sqlite_schema))
        sqlite_context=exercise(reference,"actual SQLite v3 schema, source-mapped reference")
        sqlite_snapshot=reference.snapshot()
        restart_restore_checks(reference,sqlite_context)
        require(reference.snapshot()==sqlite_snapshot,"SQLite read/refusal checks preserve exact snapshot")
        postgres.start()
        postgres.bootstrap(pg_schema)
        candidate=Domain(postgres)
        context=exercise(candidate,"actual PostgreSQL translated v3 schema")
        require(context[0]==sqlite_context[0],"normalized lifecycle, evidence, approval and concurrent history equal SQLite reference")
        before=candidate.snapshot()
        postgres.stop()
        postgres.start_server()
        require(candidate.snapshot()==before,"PostgreSQL restart preserves exact full fixture snapshot")
        restart_restore_checks(candidate,context)
        require(candidate.snapshot()==before,"PostgreSQL post-restart refusals preserve snapshot")
        postgres.restore()
        require(candidate.snapshot()==before,"PostgreSQL logical restore preserves exact full fixture snapshot")
        restart_restore_checks(candidate,context)
        require(candidate.snapshot()==before,"PostgreSQL restored refusals preserve snapshot")
    finally:
        postgres.stop()
        shutil.rmtree(directory)
    print("PASS: Workboard-shaped SQLite/PostgreSQL parity and confirmed disposable teardown",flush=True)


if __name__=="__main__":
    main()
