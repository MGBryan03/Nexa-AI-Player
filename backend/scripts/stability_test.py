import json
import statistics
import subprocess
import sys
import time
import urllib.request
from datetime import datetime, timezone
from pathlib import Path

BACKEND_DIR = Path(__file__).resolve().parents[1]
VENV_PYTHON = BACKEND_DIR / ".venv" / "Scripts" / "python.exe"
BASE_URL = "http://127.0.0.1:8765"


def fetch_json(path: str) -> tuple[dict, float]:
    t0 = time.perf_counter()
    with urllib.request.urlopen(f"{BASE_URL}{path}", timeout=3.0) as resp:
        data = json.loads(resp.read().decode("utf-8"))
    latency_ms = (time.perf_counter() - t0) * 1000.0
    return data, latency_ms


def main() -> None:
    duration_seconds = int(sys.argv[1]) if len(sys.argv) > 1 else 900  # 15 minutos padrão
    interval_seconds = 5.0

    print(f"[INFO] Iniciando servidor para teste de estabilidade ({duration_seconds}s)...")
    proc = subprocess.Popen([str(VENV_PYTHON), str(BACKEND_DIR / "run.py")], cwd=str(BACKEND_DIR))

    try:
        # Aguarda servidor ficar pronto
        for _ in range(30):
            try:
                fetch_json("/api/v1/health")
                break
            except Exception:
                time.sleep(0.5)

        initial_metrics, _ = fetch_json("/api/v1/system/metrics")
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
            iteration += 1
            try:
                _, lat_h = fetch_json("/api/v1/health")
                m_data, lat_m = fetch_json("/api/v1/system/metrics")
                latencies_health.append(lat_h)
                latencies_metrics.append(lat_m)
                ram_samples.append(m_data["process"]["memory_rss_mb"])
                cpu_samples.append(m_data["process"]["cpu_percent"])
                thread_samples.append(m_data["process"]["threads_count"])

                if iteration % 12 == 0:  # Loga a cada ~1 minuto
                    elapsed = int(time.monotonic() - start_time)
                    print(
                        f"[{elapsed:>3}s] RAM: {ram_samples[-1]:.2f} MB | "
                        f"CPU Proc: {cpu_samples[-1]:.2f}% | "
                        f"Lat Metrics: {lat_m:.2f} ms | Threads: {thread_samples[-1]}"
                    )
            except Exception as exc:
                errors += 1
                print(f"[ERRO] Falha na iteração {iteration}: {exc}")

            time.sleep(interval_seconds)

        print("\n=== RESUMO DO TESTE DE ESTABILIDADE ===")
        print(f"Concluído em: {datetime.now(timezone.utc).isoformat()}")
        print(f"Duração total: {duration_seconds}s | Iterações: {iteration} | Erros: {errors}")
        print(f"RAM Inicial: {ram_samples[0]:.2f} MB | RAM Final: {ram_samples[-1]:.2f} MB | Máx: {max(ram_samples):.2f} MB")
        print(f"CPU Média do Processo: {statistics.mean(cpu_samples):.2f}%")
        print(f"Latência Média /health: {statistics.mean(latencies_health):.2f} ms")
        print(f"Latência Média /system/metrics: {statistics.mean(latencies_metrics):.2f} ms")
        print(f"Threads (mín/máx): {min(thread_samples)} / {max(thread_samples)}")
    finally:
        print("[INFO] Encerrando servidor...")
        proc.terminate()
        proc.wait(timeout=10)
        print(f"[OK] Processo encerrado com código {proc.returncode}.")


if __name__ == "__main__":
    main()
