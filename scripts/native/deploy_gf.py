"""Ship a tested Windows Rust runtime. Never activate implicitly."""
import argparse
import base64
from datetime import datetime, timezone
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess as sp
import time
import tomllib

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
EXE = ROOT / "target/release/dualcontextrust.exe"
FILES = dict(sha256=EXE, crawler=HERE / "crawler.py", remote=HERE / "Activate-GF.ps1",
             install=HERE / "Install-Services.ps1", guide=HERE / "README.md")
SSH = ["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "ConnectTimeout=6"]
GF = "C:/Users/Public/Desktop/DualContext"


def require(ok, reason):
    if not ok:
        raise SystemExit(reason)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git(*args):
    return sp.check_output(["git", "-C", ROOT, *args], encoding="utf8").strip()


def published():
    require(Path(git("rev-parse", "--show-toplevel")).resolve() == ROOT, "Unexpected repository")
    require(git("branch", "--show-current") == "main" and not git("status", "--porcelain"),
            "Require clean main")
    rev = git("rev-parse", "HEAD")
    require(git("ls-remote", "origin", "refs/heads/main") == rev + "\trefs/heads/main",
            "Publish main first")
    return rev


def manifest(rev):
    proof = json.loads((ROOT / "target/native-test/passed.json").read_text("utf8"))
    require(proof["ruventRestart"] is True and proof["sha256"] == digest(EXE),
            "Run the local integration test against the release binary")
    packages = tomllib.loads((ROOT / "Cargo.lock").read_text("utf8"))["package"]
    versions = {(p["version"], p["source"].split("#")[-1]) for p in packages
                if p["name"] == "ruvent" or p["name"].startswith("ruvent-")}
    require(len(versions) == 1, "Inconsistent Ruvent revisions")
    version, commit = versions.pop()
    return dict(commit=rev, ruvent=version, ruventCommit=commit,
                **{key: digest(src) for key, src in FILES.items()})


def remote(script):
    code = f"""
    [Console]::OutputEncoding=[Text.Encoding]::UTF8
    $ErrorActionPreference='Stop'
    $ProgressPreference='SilentlyContinue'
    if($env:COMPUTERNAME -ne 'DESKTOP-2G4A3A8'){{throw 'Unexpected GF host'}}
    Set-Location -LiteralPath '{GF}'
    {script}
    """
    encoded = base64.b64encode(code.encode("utf-16le")).decode()
    result = sp.run(["ssh", *SSH, "gf", "powershell.exe", "-NoProfile", "-NonInteractive",
                     "-OutputFormat", "Text", "-EncodedCommand", encoded],
                    stdout=sp.PIPE, encoding="utf8", errors="replace")
    print(result.stdout, flush=True)
    require(result.returncode == 0, "GF command failed. Check status before retrying.")
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    stages = parser.add_mutually_exclusive_group(required=True)
    for mode in ("CheckOnly", "Prepare", "StageOnly", "CheckCandidate", "Deploy"):
        stages.add_argument("-" + mode, dest="mode", action="store_const", const=mode)
    stages.add_argument("-ResumeRun", metavar="COMMIT", help="Read status only")
    args = parser.parse_args()
    if args.ResumeRun is not None:
        require(re.fullmatch("[0-9a-f]{40}", args.ResumeRun), "Invalid revision")
        remote(f"""Get-Content -LiteralPath './staging/{args.ResumeRun}/status.txt' -Encoding UTF8
                   Get-FileHash -LiteralPath './bin/dualcontextrust.exe' | Format-List Hash
                   Get-Service DualContext* | Format-Table Name,Status""")
        return
    mode = args.mode
    rev = published()
    folder = ROOT / "target/gf-releases" / rev
    if mode in ("CheckOnly", "Prepare", "StageOnly", "Deploy"):
        sp.run(["cargo", "build", "--release", "--locked", "--offline"], cwd=ROOT, check=True)
    data = manifest(rev)
    print(rev, data["ruvent"], data["sha256"], flush=True)
    require(published() == rev, "Revision changed")
    if mode == "CheckOnly":
        return
    meta = folder / "release.json"
    if mode == "Prepare":
        folder.mkdir(parents=True, exist_ok=True)
        for src in FILES.values():
            shutil.copyfile(src, folder / src.name)
        meta.write_text(json.dumps(data, indent=2), encoding="utf8")
    require(json.loads(meta.read_text("utf8")) == data and
            all(digest(folder / src.name) == data[k] for k, src in FILES.items()),
            "Local candidate does not match")
    stage = f"{GF}/staging/{rev}"
    if mode in ("Prepare", "StageOnly"):
        remote(f"New-Item -ItemType Directory -Path '{stage}' -Force | Out-Null")
        sp.run(["scp", "-q", *SSH, *(folder / src.name for src in FILES.values()), meta,
                f"gf:{stage}/"], check=True)
        if mode == "StageOnly":
            return

    def execute(step):
        return remote(f"""
        $script='{stage}/Activate-GF.ps1'
        if((Get-FileHash -LiteralPath $script).Hash -ne '{data["remote"]}' -or
           (Get-FileHash -LiteralPath '{stage}/release.json').Hash -ne '{digest(meta)}'){{
            throw 'Remote worker or manifest mismatch'
        }}
        & $script -Mode {step} -Revision {rev} -Hash {data["sha256"]}
        """)

    started = time.monotonic()
    ready = execute("CheckCandidate")
    require(f"Ready {rev} {data['sha256']}" in ready, "Candidate not ready")
    if mode == "Deploy":
        require(published() == rev, "Revision changed before activation")
        output = execute("Deploy")
        require("Committed" in output or f"Already active {rev}" in output, "Check GF status")
        with (folder / "deploy.log").open("a", encoding="utf8") as log:
            log.write(f"{datetime.now(timezone.utc).isoformat()} {time.monotonic()-started:.1f}s\n")
            log.write(ready + output)


if __name__ == "__main__":
    start = time.monotonic()
    try:
        main()
    finally:
        print(f"Elapsed {time.monotonic()-start:.1f}s")
