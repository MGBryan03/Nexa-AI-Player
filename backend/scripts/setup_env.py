import shutil
import subprocess
import sys
from pathlib import Path

BACKEND_DIR = Path(__file__).resolve().parents[1]
VENV_DIR = BACKEND_DIR / ".venv"
LOCK_FILE = BACKEND_DIR / "requirements-lock.txt"
DEV_FILE = BACKEND_DIR / "requirements-dev.txt"

def find_python_311() -> list[str]:
    if sys.version_info[:2] == (3, 11):
        return [sys.executable]

    if shutil.which("py"):
        res = subprocess.run(["py", "-3.11", "-c", "import sys; print(sys.executable)"], capture_output=True, text=True)
        if res.returncode == 0 and res.stdout.strip():
            return [res.stdout.strip()]

    for candidate in ("python3.11", "python"):
        exe = shutil.which(candidate)
        if exe:
            res = subprocess.run(
                [exe, "-c", "import sys; print(f'{sys.version_info.major}.{sys.version_info.minor}')"],
                capture_output=True,
                text=True,
            )
            if res.returncode == 0 and res.stdout.strip() == "3.11":
                return [exe]

    raise RuntimeError(
        "Python 3.11 não encontrado no sistema. Instale o Python 3.11.x antes de configurar o backend."
    )

def main() -> None:
    try:
        py_cmd = find_python_311()
    except RuntimeError as exc:
        print(f"[ERRO] {exc}", file=sys.stderr)
        sys.exit(1)

    print(f"[OK] Python 3.11 localizado: {py_cmd[0]}")

    if not VENV_DIR.exists():
        print("[INFO] Criando ambiente virtual em backend/.venv ...")
        subprocess.run([*py_cmd, "-m", "venv", str(VENV_DIR)], check=True)

    venv_python = VENV_DIR / "Scripts" / "python.exe"
    if not venv_python.exists():
        venv_python = VENV_DIR / "bin" / "python"

    subprocess.run([str(venv_python), "-m", "pip", "install", "--upgrade", "pip"], check=True)

    req_target = LOCK_FILE if LOCK_FILE.exists() and LOCK_FILE.stat().st_size > 0 else DEV_FILE
    print(f"[INFO] Instalando dependências a partir de {req_target.name} ...")
    subprocess.run([str(venv_python), "-m", "pip", "install", "-r", str(req_target)], check=True)
    print("[OK] Ambiente Python 3.11 configurado com sucesso.")

if __name__ == "__main__":
    main()

