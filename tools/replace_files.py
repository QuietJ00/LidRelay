"""Put a prepared set of worker files in place, or leave the old set untouched.

usage: replace_files.py BASE STAGE
STAGE is a folder inside BASE, so every replacement is a rename on one volume.
"""
import os
import pathlib
import shutil
import sys
import tempfile


def replace(base, stage):
    base, stage = pathlib.Path(base), pathlib.Path(stage)
    files = sorted(p.relative_to(stage) for p in stage.rglob("*") if not p.is_dir())
    if not files:
        raise SystemExit("Nothing to install")
    # The runner goes last: it is what starts new jobs.
    files.sort(key=lambda p: p.name == "lidrelay-runner")
    for name in files:
        target = base / name
        if (stage / name).is_symlink() or target.is_symlink() or (target.exists() and not target.is_file()):
            raise SystemExit(f"Unexpected file: {name}")
        if any(p.is_symlink() for p in target.parents if base in p.parents):
            raise SystemExit(f"Unexpected folder: {name.parent}")
    backup = pathlib.Path(tempfile.mkdtemp(prefix=".previous-", dir=base))
    done, restored = [], False
    try:
        for name in files:
            target = base / name
            target.parent.mkdir(parents=True, exist_ok=True)
            if target.exists():
                (backup / name).parent.mkdir(parents=True, exist_ok=True)
                os.link(target, backup / name)
            # Record it first. An interrupt can arrive right after the replacement.
            done.append(name)
            os.replace(stage / name, target)
        restored = True
    except BaseException:
        for name in reversed(done):
            if (backup / name).exists():
                os.replace(backup / name, base / name)
            else:
                (base / name).unlink(missing_ok=True)
        restored = True
        raise
    finally:
        # Keep the old files if restoring them failed.
        if restored:
            shutil.rmtree(backup)


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit(__doc__)
    replace(*sys.argv[1:])
