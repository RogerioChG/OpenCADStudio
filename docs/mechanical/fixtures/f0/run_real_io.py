#!/usr/bin/env python3
"""Consumidor combinado reproduzível; manifestos e saída da compilação ficam fora do repositório.

Uso: python3 docs/mechanical/fixtures/f0/run_real_io.py
OCS_F0_EVIDENCE_DIR controla os desenhos/instantâneos gerados. O Cargo usa o
target da raiz por padrão; CARGO_TARGET_DIR pode escolher um cache de
compilação isolado.
"""
import json
import os
from pathlib import Path
import shutil
import subprocess

source = Path(__file__).resolve().parent
repo = source.parents[3]
harness = Path(os.environ.get("OCS_F0_HARNESS_DIR", "/tmp/opencad-f0-io-harness"))
harness.mkdir(parents=True, exist_ok=True)
quote = lambda path: json.dumps(str(path))
manifest = f'''[package]
name = "opencad-f0-real-io-proof"
version = "0.0.0"
edition = "2021"
publish = false
[workspace]
[dependencies]
ocs_io = {{ path = {quote(repo / "crates/ocs_io")} }}
ocs_session = {{ path = {quote(repo / "crates/ocs_session")} }}
ocs_mechanical = {{ path = {quote(repo / "crates/ocs_mechanical")} }}
serde_json = "1"
document = {{ package = "opencaddocument", git = "https://github.com/HakanSeven12/opencaddocument.git", rev = "78f2bc0290c30343117badc47340607285927048", features = ["serde", "mline-pilot"] }}
[[test]]
name = "mechanical_f0_real_io"
path = {quote(source / "io_harness.rs")}
'''
# Preserva a resolução dos patches de codec/UI do checkout e os perfis de
# compilação. Sem eles, o teste usaria outra fonte do iced e recompilaria as
# dependências otimizadas do codec com outro perfil, apesar de copiar o Cargo.lock.
root_manifest = (repo / "Cargo.toml").read_text()
patch_start = root_manifest.index("[patch.")
patch_end = root_manifest.index("[target.", patch_start)
profile_start = root_manifest.index("[profile.dev]")
profile_end = root_manifest.index("[profile.release]", profile_start)
patches = root_manifest[patch_start:patch_end]
# Um workspace avulso também precisa levar os patches git da raiz, incluindo
# o codec vendorizado exato, com o caminho resolvido a partir da raiz original.
patches = patches.replace('path = "vendor/acadrust"', 'path = ' + quote(repo / "vendor/acadrust"))
manifest += patches
manifest += root_manifest[profile_start:profile_end]
(harness / "Cargo.toml").write_text(manifest)
# Semeia as resoluções exatas do checkout; o Cargo só acrescenta o consumidor
# avulso e alguma dependência alcançável aqui mas não habilitada no lock da aplicação.
shutil.copyfile(repo / "Cargo.lock", harness / "Cargo.lock")
environment = os.environ.copy()
environment.setdefault("CARGO_TARGET_DIR", str(repo / "target"))
raise SystemExit(subprocess.call([
    "cargo", "test", "--offline", "--manifest-path", str(harness / "Cargo.toml"),
    "--test", "mechanical_f0_real_io", "--", "--nocapture", "--test-threads=1",
], env=environment))
