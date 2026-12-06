import importlib.metadata as importlib_metadata
import sys
from pathlib import Path

BACKEND_DIR = Path(__file__).resolve().parents[1]
LOCK_FILE = BACKEND_DIR / "requirements-lock.txt"

def parse_lockfile(path: Path) -> dict[str, str]:
    locked: dict[str, str] = {}
    for raw_line in path.read_text(encoding="utf-8").splitlines():
        line = raw_line.strip()
        if not line or line.startswith("#"):
            continue
        if "==" not in line:
            raise ValueError(f"Dependência sem versão exata no lockfile: '{line}'")
        name, version = line.split("==", 1)
        locked[name.strip().lower()] = version.strip()
    return locked

def main() -> None:
    if sys.version_info[:2] != (3, 11):
        print(
            f"[ERRO] Versão incompatível: Python {sys.version.split()[0]}. Exigido: Python 3.11.x.",
            file=sys.stderr,
        )
        sys.exit(1)

    if not LOCK_FILE.exists():
        print(f"[ERRO] Lockfile oficial não encontrado: {LOCK_FILE}", file=sys.stderr)
        sys.exit(1)

    locked_packages = parse_lockfile(LOCK_FILE)
    if not locked_packages:
        print("[ERRO] O arquivo requirements-lock.txt está vazio.", file=sys.stderr)
        sys.exit(1)

    errors: list[str] = []
    for pkg_name, expected_version in locked_packages.items():
        try:
            installed_version = importlib_metadata.version(pkg_name)
            if installed_version != expected_version:
                errors.append(f"{pkg_name}: instalado={installed_version}, exigido={expected_version}")
        except importlib_metadata.PackageNotFoundError:
            errors.append(f"{pkg_name}: não instalado (exigido={expected_version})")

    if errors:
        print("[ERRO] Divergência nas dependências congeladas:", file=sys.stderr)
        for err in errors:
            print(f"  - {err}", file=sys.stderr)
        sys.exit(1)

    print(f"[OK] Python {sys.version.split()[0]} | Todas as {len(locked_packages)} dependências do lockfile verificadas.")

if __name__ == "__main__":
    main()
