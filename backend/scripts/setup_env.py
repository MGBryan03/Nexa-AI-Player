import os
import shutil
import subprocess
import sys
from pathlib import Path

BACKEND_DIR = Path(__file__).resolve().parents[1]
VENV_DIR = BACKEND_DIR / ".venv"
LOCK_FILE = BACKEND_DIR / "requirements-lock.txt"

def get_venv_python() -> Path:
    if os.name == "nt":
        return VENV_DIR / "Scripts" / "python.exe"
    return VENV_DIR / "bin" / "python"

def check_python_binary_version(python_bin: Path | str) -> tuple[bool, str]:
    try:
        out = subprocess.check_output(
            [str(python_bin), "-c", "import sys; print(f'{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}')"],
            stderr=subprocess.STDOUT,
            text=True,
        ).strip()
        return out.startswith("3.11."), out
    except Exception as exc:
        return False, str(exc)

def find_python_311() -> list[str]:
    if sys.version_info[:2] == (3, 11):
        return [sys.executable]

    if os.name == "nt" and shutil.which("py"):
        res = subprocess.run(["py", "-3.11", "-c", "import sys; print(sys.executable)"], capture_output=True, text=True)
        if res.returncode == 0 and res.stdout.strip():
            return ["py", "-3.11"]

    candidate = shutil.which("python3.11")
    if candidate:
        return [candidate]

    raise RuntimeError(
        "Python 3.11.x não encontrado no sistema. Instale o Python 3.11 (64-bit) antes de configurar o backend."
    )

def main() -> None:
    if not LOCK_FILE.exists():
        print(f"[ERRO] Arquivo de dependências congeladas ausente: {LOCK_FILE}", file=sys.stderr)
        sys.exit(1)

    py311_cmd = find_python_311()
    venv_python = get_venv_python()

    if VENV_DIR.exists():
        if not venv_python.exists():
            print(
                f"[ERRO] O diretório '{VENV_DIR}' existe, mas está corrompido (interpretador ausente).\n"
                f"       Remova a pasta '{VENV_DIR}' manualmente e execute novamente o setup.",
                file=sys.stderr,
            )
            sys.exit(1)

        is_valid, detected = check_python_binary_version(venv_python)
        if not is_valid:
            print(
                f"[ERRO] Ambiente virtual existente incompatível (detectado: Python {detected}; exigido: Python 3.11.x).\n"
                f"       Para evitar conflitos, remova '{VENV_DIR}' (ex: rm -rf backend/.venv) e execute o setup novamente.",
                file=sys.stderr,
            )
            sys.exit(1)
        print(f"[INFO] Ambiente virtual existente validado (Python {detected}).")
    else:
        print(f"[INFO] Criando ambiente virtual isolado em {VENV_DIR} com Python 3.11...")
        subprocess.run([*py311_cmd, "-m", "venv", str(VENV_DIR)], check=True)

    print("[INFO] Atualizando pip e instalando exclusivamente dependências congeladas (requirements-lock.txt)...")
    subprocess.run([str(venv_python), "-m", "pip", "install", "--upgrade", "pip"], check=True)
    subprocess.run(
        [str(venv_python), "-m", "pip", "install", "--no-deps", "-r", str(LOCK_FILE)],
        check=True,
    )
    print("[OK] Ambiente virtual Python 3.11 configurado de forma reproduzível.")

if __name__ == "__main__":
    try:
        main()
    except Exception as exc:
        print(f"[ERRO] {exc}", file=sys.stderr)
        sys.exit(1)
