import json
import os
import secrets
import signal
import socket
import statistics
import subprocess
import sys
import time
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

BACKEND_DIR = Path(__file__).resolve().parents[1]
VENV_PYTHON = BACKEND_DIR / ".venv" / "Scripts" / "python.exe"
LOG_FILE = BACKEND_DIR / "logs" / "backend.jsonl"
HOST = "127.0.0.1"
PORT = 8765
BASE_URL = f"http://{HOST}:{PORT}"
SESSION_TOKEN = secrets.token_hex(32)

def is_port_in_use(host: str, port: int) -> bool:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as sock:
        return sock.connect_ex((host, port)) == 0

def fetch_json(path: str) -> tuple[dict, float]:
    t0 = time.perf_counter()
    req = urllib.request.Request(f"{BASE_URL}{path}", headers={"X-Nexa-Token": SESSION_TOKEN})
    with urllib.request.urlopen(req, timeout=3.0) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    latency_ms = (time.perf_counter() - t0) * 1000.0
    return data, latency_ms

def run_graceful_shutdown_verification(proc: subprocess.Popen) -> None:
    print("[INFO] Testando encerramento controlado (gracioso) do processo...")
    initial_log_size = LOG_FILE.stat().st_size if LOG_FILE.exists() else 0

    if os.name == "nt":
        proc.send_signal(signal.CTRL_BREAK_EVENT)
    else:
        proc.send_signal(signal.SIGINT)

    try:
        exit_code = proc.wait(timeout=10)
    except subprocess.TimeoutExpired:
        proc.kill()
        raise RuntimeError("Timeout aguardando encerramento gracioso do backend.")

    new_logs = ""
    if LOG_FILE.exists():
        with LOG_FILE.open("r", encoding="utf-8") as f:
            f.seek(initial_log_size)
            new_logs = f.read()

    if "shutdown_complete" not in new_logs:
        raise RuntimeError("O ciclo de limpeza (lifespan shutdown_complete) não foi registrado nos logs.")

    print(f"[OK] Encerramento controlado comprovado nos logs (código de saída: {exit_code}).")

def main() -> None:
    duration_seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 900
    interval_seconds = 5.0

    if is_port_in_use(HOST, PORT):
        print(f"[ERRO] A porta {PORT} já está ocupada antes do teste. Encerre instâncias existentes primeiro.", file=sys.stderr)
        sys.exit(1)

    creationflags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
    print(f"[INFO] Iniciando instância dedicada do backend para teste ({duration_seconds}s)...")
    proc = subprocess.Popen(
        [str(VENV_PYTHON), str(BACKEND_DIR / "run.py")],
        cwd=str(BACKEND_DIR),
        env={**os.environ, "NEXA_SESSION_TOKEN": SESSION_TOKEN},
        creationflags=creationflags,
    )

    try:
        ready = False
        for _ in range(30):
            if proc.poll() is not None:
                raise RuntimeError(f"O backend encerrou prematuramente durante a inicialização (código {proc.returncode}).")
            try:
                fetch_json("/api/v1/health")
                ready = True
                break
            except Exception:
                time.sleep(0.5)

        if not ready:
            raise RuntimeError("Timeout aguardando inicialização do backend.")

        initial_metrics, _ = fetch_json("/api/v1/system/metrics")
        reported_pid = initial_metrics["process"]["pid"]
        if reported_pid != proc.pid:
            raise RuntimeError(f"PID divergente! Esperado={proc.pid}, respondido pela API={reported_pid}.")

        print(f"[OK] Identidade do processo validada (PID={proc.pid}).")

        ram_samples = [initial_metrics["process"]["memory_rss_mb"]]
        cpu_samples = [initial_metrics["process"]["cpu_percent"]]
        thread_samples = [initial_metrics["process"]["threads_count"]]
        latencies_health: list[float] = []
        latencies_metrics: list[float] = []
        errors = 0

        start_time = time.monotonic()
        end_time = start_time + duration_seconds
        iteration = 0

        while time.monotonic() < end_time:
            if proc.poll() is not None:
                raise RuntimeError(f"O processo filho encerrou inesperadamente durante o teste (código {proc.returncode}).")

            iteration += 1
            try:
                _, lat_h = fetch_json("/api/v1/health")
                m_data, lat_m = fetch_json("/api/v1/system/metrics")
                if m_data["process"]["pid"] != proc.pid:
                    raise RuntimeError("Alteração inesperada de PID durante a execução.")

                latencies_health.append(lat_h)
                latencies_metrics.append(lat_m)
                ram_samples.append(m_data["process"]["memory_rss_mb"])
                cpu_samples.append(m_data["process"]["cpu_percent"])
                thread_samples.append(m_data["process"]["threads_count"])

                if iteration % 12 == 0 or duration_seconds < 60:
                    elapsed = int(time.monotonic() - start_time)
                    print(
                        f"[{elapsed:>3}s] PID={proc.pid} | RAM: {ram_samples[-1]:.2f} MB | "
                        f"CPU Proc: {cpu_samples[-1]:.2f}% | Lat Metrics: {lat_m:.2f} ms | Threads: {thread_samples[-1]}"
                    )
            except Exception as exc:
                errors += 1
                print(f"[ERRO] Falha na iteração {iteration}: {exc}")

            time.sleep(min(interval_seconds, max(0.1, end_time - time.monotonic())))

        print("\n=== RESUMO DO TESTE DE ESTABILIDADE ===")
        print(f"Concluído em: {datetime.now(timezone.utc).isoformat()} | PID validado: {proc.pid}")
        print(f"Duração total: {duration_seconds}s | Iterações: {iteration} | Erros: {errors}")
        print(f"RAM Inicial: {ram_samples[0]:.2f} MB | RAM Final: {ram_samples[-1]:.2f} MB | Máx: {max(ram_samples):.2f} MB")
        print(f"CPU Média do Processo: {statistics.mean(cpu_samples):.2f}%")
        print(f"Latência Média /health: {statistics.mean(latencies_health):.2f} ms")
        print(f"Latência Média /system/metrics: {statistics.mean(latencies_metrics):.2f} ms")
        print(f"Threads (mín/máx): {min(thread_samples)} / {max(thread_samples)}")

        run_graceful_shutdown_verification(proc)
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=5)

if __name__ == "__main__":
    main()
