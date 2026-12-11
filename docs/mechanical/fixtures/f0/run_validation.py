#!/usr/bin/env python3
"""Roda uma validação com evidência datada e limitada à revisão (sem despejar o ambiente).

python3 docs/mechanical/fixtures/f0/run_validation.py LABEL COMMAND [ARGS...]
"""
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
from zoneinfo import ZoneInfo

source = Path(__file__).resolve().parent
repo = source.parents[3]
label, *command = sys.argv[1:]
if not command or Path(label).name != label:
    raise SystemExit("Usage: run_validation.py LABEL COMMAND [ARGS...]")
evidence = Path(os.environ.get("OCS_F0_EVIDENCE_DIR", "/tmp/opencad-f0-evidence/io"))
evidence.mkdir(parents=True, exist_ok=True)
environment = os.environ.copy()
environment["OCS_F0_EVIDENCE_DIR"] = str(evidence.resolve())

def time():
    return datetime.now(ZoneInfo("America/Sao_Paulo")).isoformat()

def git(*arguments):
    return subprocess.check_output(["git", *arguments], cwd=repo, text=True).strip()

def sources(stage):
    paths = [*source.glob("*.rs"), *source.glob("*.py"), source / "expected.json",
             repo / "Cargo.lock", repo / "Cargo.toml", repo / ".cargo/config.toml",
             repo / "crates/ocs_session/Cargo.toml", repo / "crates/ocs_io/Cargo.toml",
             repo / "crates/ocs_io/src/io/mod.rs", repo / "crates/ocs_save/src/lib.rs",
             *repo.glob("crates/ocs_save/src/legacy_dwg_units*.rs"),
             *repo.glob("crates/ocs_web_worker/src/lib.rs"),
             repo / "crates/ocs_session/tests/mechanical_f0_io.rs",
             *repo.glob("crates/ocs_session/src/mechanical/*.rs"),
             *repo.glob("crates/ocs_mechanical/src/*.rs")]
    hashes = {}
    for path in sorted(paths):
        relative = path.relative_to(repo)
        content = path.read_bytes()
        snapshot = evidence / f"{label}-sources-{stage}" / relative
        snapshot.parent.mkdir(parents=True, exist_ok=True)
        snapshot.write_bytes(content)
        hashes[str(relative)] = hashlib.sha256(content).hexdigest()
    return hashes

metadata = {"command": command, "cwd": str(repo), "started_brasilia": time(),
            "strict_r14_diagnostic": "OCS_F0_STRICT_R14" in environment,
            "branch": git("branch", "--show-current"), "head": git("rev-parse", "HEAD"),
            "status_before": git("status", "--short"), "sha256_before": sources("before")}
log_path = evidence / f"{label}.log"
metadata_path = evidence / f"{label}.json"
metadata_path.write_text(json.dumps(metadata, indent=2, ensure_ascii=False) + "\n")
with log_path.open("w") as log:
    log.write(json.dumps({key: metadata[key] for key in ("command", "started_brasilia", "head", "branch")}) + "\n")
    log.flush()
    result = subprocess.run(command, cwd=repo, env=environment, stdout=log, stderr=subprocess.STDOUT)
metadata.update({"finished_brasilia": time(), "exit_code": result.returncode,
                 "status_after": git("status", "--short"), "sha256_after": sources("after")})
metadata_path.write_text(json.dumps(metadata, indent=2, ensure_ascii=False) + "\n")
print(f"{label}: exit={result.returncode}; log={log_path}; metadata={metadata_path}")
raise SystemExit(result.returncode)
