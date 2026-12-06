import importlib.metadata
import subprocess
import sys
from pathlib import Path

REQUIRED_PACKAGES = {
    "fastapi": "0.115.6",
    "uvicorn": "0.34.0",
    "pydantic": "2.10.4",
    "pydantic-settings": "2.7.1",
    "psutil": "6.1.1",
    "pytest": "8.3.4",
    "httpx": "0.28.1",
    "ruff": "0.8.4",
}

def main() -> None:
    if sys.version_info[:2] != (3, 11):
        print(
            f"[ERRO] Versão incompatível detectada: Python {sys.version_info.major}.{sys.version_info.minor}. "
            "Este backend exige Python 3.11.",
            file=sys.stderr,
        )
        sys.exit(1)

    missing_or_mismatch: list[str] = []
    for pkg, expected_version in REQUIRED_PACKAGES.items():
        try:
            installed = importlib.metadata.version(pkg)
            if installed != expected_version:
                missing_or_mismatch.append(f"{pkg} (esperado {expected_version}, instalado {installed})")
        except importlib.metadata.PackageNotFoundError:
            missing_or_mismatch.append(f"{pkg} (não instalado)")

    if missing_or_mismatch:
        print("[ERRO] Inconsistência nas dependências congeladas:", file=sys.stderr)
        for item in missing_or_mismatch:
            print(f"  - {item}", file=sys.stderr)
        sys.exit(1)

    pip_check = subprocess.run([sys.executable, "-m", "pip", "check"], capture_output=True, text=True)
    if pip_check.returncode != 0:
        print(f"[ERRO] Falha no pip check:\n{pip_check.stdout}\n{pip_check.stderr}", file=sys.stderr)
        sys.exit(1)

    lock_file = Path(__file__).resolve().parents[1] / "requirements-lock.txt"
    if not lock_file.exists() or lock_file.stat().st_size == 0:
        print("[ERRO] Arquivo requirements-lock.txt ausente ou vazio.", file=sys.stderr)
        sys.exit(1)

    print(f"[OK] Python {sys.version.split()[0]} | Dependências congeladas e consistentes.")

if __name__ == "__main__":
    main()

