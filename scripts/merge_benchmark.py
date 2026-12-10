#!/usr/bin/env python3
"""Consolidação do benchmark do Nexa AI Player — Fase 09.2 (v0.9.2).

Trabalha SOMENTE com os valores recebidos do coletor
(scripts/benchmark-fase-09.ps1). Regras (§12.4 da especificação da Fase 09.2):

- overlay_effective_hz = MEDIDA (delta de snapshots_emitted / duração do
  estágio, a partir dos contadores do overlay nas amostras) ou null.
- abandoned_sessions = contador VERIFICADO (sessões iniciadas - sessões
  encerradas nos eventos do diagnostics.jsonl); null se os eventos não
  permitirem verificar.
- Durações = tempo EFETIVAMENTE decorrido por estágio (stage_meta do bruto).
- sample_count = quantidade registrada.
- FPS/latência = medidos ou null.
- Ciclos = resultado individual por ciclo (window_cycles.results), reconstruído
  a partir dos eventos window_created/window_destroyed; se os eventos não
  permitirem reconstruir os 10 ciclos, cycles_verified=false e status parcial.
- Falha de coleta = erro registrado; cenário incompleto = status parcial.
- NUNCA preenche valores ausentes com números ideais (sem overlay_effective_hz
  fixo 2,0/1,0, sem abandoned_sessions = 0, sem ciclos digitados).

Uso:
    merge_benchmark.py <raw.jsonl> [diagnostics.jsonl] [saída.json] [--mode quick|full]
                       [--template docs/benchmark-fase-09-windows.json]

Padrões sensatos quando os opcionais são omitidos (relativos à raiz do repo,
que é o pai do diretório deste script):
    diagnostics: <scripts>/benchmark-run-<timestamp>/diagnostics.jsonl — sem
        padrão fixo: se não for informado, o merge usa os eventos embutidos no
        bruto (linhas "event"/"cycles_window") e registra a ausência.
    saída: docs/benchmark-fase-09-2-windows.json
    template: docs/benchmark-fase-09-windows.json (0.9.1 — registro histórico;
        usado APENAS como modelo de estrutura; nenhum número é reaproveitado).

O arquivo 0.9.1 NUNCA é alterado por este script.
"""

import argparse
import copy
import datetime
import json
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
DEFAULT_TEMPLATE = REPO_ROOT / "docs" / "benchmark-fase-09-windows.json"
DEFAULT_OUTPUT = REPO_ROOT / "docs" / "benchmark-fase-09-2-windows.json"

STAGE_IDS = [
    "1_open_no_capture_no_overlay",
    "2_capturing_low_no_overlay",
    "3_capturing_low_with_overlay",
    "4_capturing_balanced_no_overlay",
    "5_capturing_balanced_with_overlay",
    "6_overlay_hidden",
    "7_stability_continuous",
    "8_after_stop",
]
CYCLES_EXPECTED = 10
DIAG_MAX_AGE_MS = 5000


def parse_ts(value):
    """ISO-8601 (com 'Z') -> datetime UTC com tzinfo, ou None."""
    if not value:
        return None
    if isinstance(value, datetime.datetime):
        return value if value.tzinfo else value.replace(tzinfo=datetime.timezone.utc)
    try:
        return datetime.datetime.fromisoformat(str(value).replace("Z", "+00:00"))
    except ValueError:
        return None


def avg(vals):
    v = [x for x in vals if x is not None]
    return round(sum(v) / len(v), 2) if v else None


def read_jsonl(path):
    """Lê JSON Lines; linhas inválidas viram erro registrado, não exceção fatal."""
    records, errors = [], []
    if path is None:
        return records, ["diagnostics_file_not_provided"]
    p = Path(path)
    if not p.exists():
        return records, [f"diagnostics_file_missing:{p}"]
    try:
        text = p.read_text(encoding="utf-8-sig")
    except OSError as exc:
        return records, [f"diagnostics_file_unreadable:{exc}"]
    for n, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        try:
            records.append(json.loads(line))
        except json.JSONDecodeError:
            errors.append(f"diagnostics_line_{n}_invalid_json")
    return records, errors


def read_raw(path):
    """Lê o bruto JSONL do coletor. Retorna (meta, stage_metas, samples, events, errors)."""
    meta, stage_metas, samples, events, errors = {}, {}, {s: [] for s in STAGE_IDS}, [], []
    p = Path(path)
    if not p.exists():
        raise SystemExit(f"Arquivo bruto nao encontrado: {p}")
    for n, line in enumerate(p.read_text(encoding="utf-8-sig").splitlines(), 1):
        if not line.strip():
            continue
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            errors.append(f"raw_line_{n}_invalid_json")
            continue
        kind = rec.get("kind", "sample")
        if kind == "meta" and "event" not in rec:
            meta = rec
        elif kind == "stage_meta":
            # A linha "stage_ended" (com elapsed_seconds medido) prevalece
            # sobre a "stage_started".
            if rec.get("event") == "stage_ended" or rec.get("stage") not in stage_metas:
                stage_metas[rec.get("stage")] = rec
        elif kind == "cycles_window":
            meta["cycles_window"] = rec
        elif kind == "event":
            events.append(rec)
        elif kind == "sample":
            stage = rec.get("stage")
            if stage in samples:
                samples[stage].append(rec)
            else:
                errors.append(f"raw_line_{n}_unknown_stage:{stage}")
        # "preflight_abort" e outros metas são ignorados aqui (o PS já abortou).
    return meta, stage_metas, samples, events, errors


def diag_sample_interval_ms(diag_samples):
    """Resolução efetiva do exportador: mediana do intervalo entre amostras (ms)."""
    ts = sorted(t for t in (parse_ts(s.get("ts")) for s in diag_samples) if t)
    gaps = [(b - a).total_seconds() * 1000 for a, b in zip(ts, ts[1:]) if (b - a).total_seconds() > 0]
    if not gaps:
        return 1000
    gaps.sort()
    return int(round(gaps[len(gaps) // 2]))


def reconstruct_cycles(diag_events, diag_samples, cycles_window):
    """Reconstrói os ciclos criado->destruído a partir dos eventos.

    Retorna (results, cycles_verified, notes). Um ciclo só existe se houver
    um par window_created -> window_destroyed (nessa ordem).
    """
    notes = []
    events = sorted(
        (e for e in diag_events if e.get("event") in
         ("window_created", "window_destroyed", "session_started", "session_ended")),
        key=lambda e: parse_ts(e.get("ts")) or datetime.datetime.min.replace(tzinfo=datetime.timezone.utc),
    )
    if cycles_window:
        start = parse_ts(cycles_window.get("started_at"))
        end = parse_ts(cycles_window.get("ended_at"))
        if start and end:
            events = [e for e in events
                      if (parse_ts(e.get("ts")) or start) >= start
                      and (parse_ts(e.get("ts")) or end) <= end]
    created = [e for e in events if e.get("event") == "window_created"]
    destroyed = [e for e in events if e.get("event") == "window_destroyed"]
    started = [e for e in events if e.get("event") == "session_started"]
    ended = [e for e in events if e.get("event") == "session_ended"]

    if not created and not destroyed:
        notes.append("cycles_unverifiable_no_window_events")
        return [], False, notes

    resolution_ms = diag_sample_interval_ms(diag_samples)
    samples_sorted = sorted(diag_samples, key=lambda s: parse_ts(s.get("ts")) or datetime.datetime.min.replace(tzinfo=datetime.timezone.utc))
    sample_times = [parse_ts(s.get("ts")) for s in samples_sorted]

    results = []
    used_destroyed = set()
    for idx, c in enumerate(created, 1):
        c_ts = parse_ts(c.get("ts"))
        if c_ts is None:
            continue
        # Primeiro window_destroyed ainda não usado, após a criação.
        d_idx, d = None, None
        for j, ev in enumerate(destroyed):
            if j in used_destroyed:
                continue
            d_ts = parse_ts(ev.get("ts"))
            if d_ts is not None and d_ts >= c_ts:
                d_idx, d = j, ev
                break
        if d is None:
            notes.append(f"cycle_{idx}_no_destroy_event")
            continue
        used_destroyed.add(d_idx)
        d_ts = parse_ts(d.get("ts"))
        session_id = c.get("session_id") or d.get("session_id")

        # startup_ms: criada - sessão iniciada (mesma sessão, antes da criação).
        startup_ms = None
        starts = [e for e in started
                  if (not session_id or e.get("session_id") in (session_id, None))
                  and parse_ts(e.get("ts")) is not None
                  and parse_ts(e.get("ts")) <= c_ts]
        if starts:
            startup_ms = int(round((c_ts - parse_ts(starts[-1].get("ts"))).total_seconds() * 1000))

        # destroy_ms: destruída - último instante visível antes da destruição,
        # com a resolução do exportador (amostras de 1 s por contrato).
        destroy_ms = None
        last_visible = None
        for s in samples_sorted:
            s_ts = parse_ts(s.get("ts"))
            if s_ts is None or s_ts > d_ts:
                continue
            overlay = s.get("overlay") or {}
            window = s.get("window") or {}
            if overlay.get("state") == "VISIBLE" or window.get("floating_window_created") is True:
                last_visible = s_ts
        if last_visible is not None:
            destroy_ms = int(round((d_ts - last_visible).total_seconds() * 1000))

        # Amostra seguinte à destruição: reserva liberada / sessão residual.
        next_sample = None
        for s, s_ts in zip(samples_sorted, sample_times):
            if s_ts is not None and s_ts > d_ts:
                next_sample = s
                break
        reservation_released = None
        residual_session = None
        floating_window_count_after = None
        if next_sample is not None:
            window = next_sample.get("window") or {}
            overlay = next_sample.get("overlay") or {}
            floating_window_count_after = window.get("floating_window_count")
            if window.get("floating_window_created") is False and overlay.get("session_id") is None:
                reservation_released = True
            elif window.get("floating_window_created") is True or overlay.get("session_id") is not None:
                reservation_released = False
            if session_id:
                if overlay.get("session_id") == session_id:
                    residual_session = True
                elif overlay.get("session_id") is None:
                    residual_session = False
        if session_id and any(e.get("session_id") == session_id
                              and parse_ts(e.get("ts")) is not None
                              and parse_ts(e.get("ts")) > d_ts for e in ended):
            residual_session = False

        results.append({
            "cycle": idx,
            "session_id": session_id,
            "generation": c.get("generation") if c.get("generation") is not None else d.get("generation"),
            "window_created_at": c.get("ts"),
            "window_destroyed_at": d.get("ts"),
            "startup_ms": startup_ms,
            "destroy_ms": destroy_ms,
            "destroy_resolution_ms": resolution_ms,
            "reservation_released": reservation_released,
            "residual_session": residual_session,
            "floating_window_count_after": floating_window_count_after,
        })

    cycles_verified = len(results) == CYCLES_EXPECTED and all(
        r["window_created_at"] and r["window_destroyed_at"] for r in results)
    if len(results) != CYCLES_EXPECTED:
        notes.append(f"cycles_reconstructed_{len(results)}_of_{CYCLES_EXPECTED}")
    return results, cycles_verified, notes


def main():
    ap = argparse.ArgumentParser(description="Consolida o benchmark Fase 09.2 (v0.9.2).")
    ap.add_argument("raw", help="arquivo bruto JSONL do coletor")
    ap.add_argument("diagnostics", nargs="?", default=None,
                    help="diagnostics.jsonl do exportador (opcional; sem ele, usam-se os eventos embutidos no bruto)")
    ap.add_argument("output", nargs="?", default=str(DEFAULT_OUTPUT),
                    help="arquivo JSON de saída (padrão: docs/benchmark-fase-09-2-windows.json)")
    ap.add_argument("--mode", choices=["quick", "full"], default=None,
                    help="modo do benchmark (padrão: lido do bruto, ou 'quick')")
    ap.add_argument("--template", default=str(DEFAULT_TEMPLATE),
                    help="modelo de estrutura (padrão: docs/benchmark-fase-09-windows.json, 0.9.1)")
    args = ap.parse_args()

    meta, stage_metas, samples, raw_events, raw_errors = read_raw(args.raw)
    mode = args.mode or meta.get("mode") or "quick"

    diag_records, diag_errors = [], []
    diag_path = args.diagnostics
    if diag_path:
        diag_records, diag_errors = read_jsonl(diag_path)
    diag_samples = [r for r in diag_records if r.get("kind") == "sample"]
    diag_events = [r for r in diag_records if r.get("kind") == "event"]
    # Sem arquivo de diagnóstico, os eventos copiados para o bruto são o fallback.
    if not diag_events and raw_events:
        diag_events = raw_events
    if not diag_samples and not diag_events and diag_path is None:
        diag_errors.append("diagnostics_not_available_events_from_raw_only")

    collection_errors = sorted(set(raw_errors + diag_errors))

    template = json.loads(Path(args.template).read_text(encoding="utf-8"))
    bm = copy.deepcopy(template)

    # --- Zera o modelo: nenhum número da 0.9.1 é reaproveitado. ---
    bm["version"] = "0.9.2"
    bm["recorded_at"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
    bm["installer_sha256"] = None
    bm["installer_artifact"] = {"filename": None, "size_bytes": None, "size_mib": None}
    bm["collector"] = {
        "method": "pid-tree (PID raiz do Start-Process + descendentes Win32_Process) + diagnostics.jsonl (NEXA_BENCHMARK_DIR)",
        "mode": mode,
        "raw_file": Path(args.raw).name,
        "diagnostics_file": Path(diag_path).name if diag_path else None,
        "root_pid": meta.get("root_pid"),
    }
    bm["notes"] = (
        "Primeiro benchmark com o coletor corrigido da Fase 09.2 (v0.9.2, modo %s): "
        "amostragem restrita a arvore de processos do Nexa (PID raiz + descendentes "
        "via Win32_Process; processos nao atribuidos registrados separadamente e nunca "
        "somados), sem encerramento por porta, metricas nativas lidas de "
        "diagnostics.jsonl (exportador Rust). Valores ausentes sao null, nunca numeros "
        "ideais. O arquivo docs/benchmark-fase-09-windows.json (0.9.1) permanece como "
        "registro historico (medicao preliminar nao isolada) e nao foi alterado." % mode
    )
    bm["sampling_method"] = dict(bm.get("sampling_method") or {})
    bm["sampling_method"]["description"] = (
        "CPU e RAM da arvore de processos do Nexa (PID raiz do benchmark + descendentes: "
        "Rust/Tauri, WebView2, backend Python gerenciado, conhost), com backend Python "
        "conectado, previa visual ativa e janela de teste propria. Processos com os "
        "mesmos nomes que nao pertencem a arvore sao registrados separadamente como "
        "unattributed_processes e nunca somados. FPS/latencia/frequencia do overlay e "
        "contadores de sessao vem de diagnostics.jsonl (1 amostra/s do exportador)."
    )
    bm["sampling_method"]["collector"] = "pid-tree + diagnostics.jsonl (Fase 09.2)"

    # --- Sessões abandonadas (verificado nos eventos; null se inverificável). ---
    started_n = sum(1 for e in diag_events if e.get("event") == "session_started")
    ended_n = sum(1 for e in diag_events if e.get("event") == "session_ended")
    if started_n == 0 and ended_n == 0:
        abandoned_sessions = None
        if diag_events:
            collection_errors.append("abandoned_sessions_unverifiable_no_session_events")
    elif ended_n > started_n:
        abandoned_sessions = None
        collection_errors.append("abandoned_sessions_unverifiable_session_events_inconsistent")
    else:
        abandoned_sessions = started_n - ended_n

    # --- Cenários: só valores recebidos; durações efetivamente decorridas. ---
    stage_metrics = {}
    all_complete = True
    for sc in bm["scenarios"]:
        sid = sc["stage"]
        ss = samples.get(sid, [])
        smeta = stage_metas.get(sid, {})
        m = sc["metrics"]
        # Zera todas as métricas do modelo antes de preencher.
        for k in list(m.keys()):
            m[k] = None
        m["sample_count"] = len(ss)

        planned = (meta.get("planned_seconds") or {}).get(sid)
        sc["duration_planned_seconds"] = planned
        elapsed = smeta.get("elapsed_seconds")
        if elapsed is None and len(ss) >= 2:
            t0, t1 = parse_ts(ss[0].get("ts")), parse_ts(ss[-1].get("ts"))
            if t0 and t1:
                elapsed = round((t1 - t0).total_seconds(), 2)
        sc["duration_seconds"] = elapsed
        if elapsed is None:
            all_complete = False
            collection_errors.append(f"scenario_{sid}_duration_unmeasured")

        if not ss:
            all_complete = False
            collection_errors.append(f"scenario_{sid}_no_samples")
            m["collection_errors"] = [f"scenario_{sid}_no_samples"]
            m["processes"] = []
            m["unattributed_processes"] = []
            stage_metrics[sid] = m
            continue

        errs = sorted({s.get("collection_error") for s in ss if s.get("collection_error")})
        if errs:
            collection_errors.extend(f"scenario_{sid}:{e}" for e in errs)
        m["collection_errors"] = errs
        m["ram_avg_mb"] = avg([s.get("ram_mb") for s in ss])
        m["cpu_avg_pct"] = avg([s.get("cpu_pct") for s in ss])
        m["process_count"] = int(round(avg([s.get("proc_count") for s in ss]))) if avg([s.get("proc_count") for s in ss]) is not None else None
        m["webview2_process_count"] = int(round(avg([s.get("wv_count") for s in ss]))) if avg([s.get("wv_count") for s in ss]) is not None else None
        m["capture_fps"] = avg([s.get("cap_fps") for s in ss])
        m["processing_fps"] = avg([s.get("proc_fps") for s in ss])
        m["preview_fps"] = avg([s.get("prev_fps") for s in ss])
        m["latency_ms"] = avg([s.get("lat_ms") for s in ss])
        m["diag_samples"] = sum(1 for s in ss if s.get("diag_available"))
        m["diag_missing_samples"] = len(ss) - m["diag_samples"]
        last = ss[-1]
        m["capture_state"] = last.get("capture_state")
        m["overlay_state"] = last.get("overlay_state")
        m["resource_pressure"] = last.get("resource_pressure")
        m["grant_state"] = last.get("grant_state")

        # overlay_effective_hz MEDIDA: delta de snapshots_emitted / duração.
        # Só faz sentido quando houve sessão de overlay no estágio; sem sessão
        # (overlay desligado) o valor é null, não 0,0.
        hz = None
        has_session = any((s.get("diag") or {}).get("session_id") for s in ss if s.get("diag_available"))
        pts = [(parse_ts(s.get("ts")), (s.get("diag") or {}).get("snapshots_emitted"))
               for s in ss if s.get("diag_available") and (s.get("diag") or {}).get("snapshots_emitted") is not None]
        pts = [(t, v) for t, v in pts if t is not None]
        if has_session and len(pts) >= 2:
            (t0, v0), (t1, v1) = pts[0], pts[-1]
            dur = (t1 - t0).total_seconds()
            if dur > 0 and v1 >= v0:
                hz = round((v1 - v0) / dur, 2)
        m["overlay_effective_hz"] = hz
        if sid == "7_stability_continuous":
            m["abandoned_sessions"] = abandoned_sessions

        m["processes"] = last.get("procs") or []
        m["unattributed_processes"] = last.get("unattributed_processes") or []
        stage_metrics[sid] = m

    # --- Ciclos (§14). ---
    cycle_results, cycles_verified, cycle_notes = reconstruct_cycles(
        diag_events, diag_samples, meta.get("cycles_window"))
    collection_errors.extend(cycle_notes)
    wc = bm["window_cycles"]
    wc["cycles_planned"] = CYCLES_EXPECTED
    wc["cycles_executed"] = len(cycle_results)
    wc["cycles_verified"] = cycles_verified
    wc["results"] = cycle_results
    wc["description"] = (
        "10 ciclos de criacao e destruicao da janela flutuante, reconstruidos "
        "individualmente a partir dos eventos window_created/window_destroyed do "
        "diagnostics.jsonl (startup_ms, destroy_ms com a resolucao do exportador, "
        "reserva liberada e sessao residual por ciclo)."
    )

    # --- Impacto do overlay: só quando ambos os lados foram medidos. ---
    imp = bm["impact_summary"]
    for k in list(imp.keys()):
        if k != "description":
            imp[k] = None
    s2 = stage_metrics.get("2_capturing_low_no_overlay", {})
    s3 = stage_metrics.get("3_capturing_low_with_overlay", {})
    s4 = stage_metrics.get("4_capturing_balanced_no_overlay", {})
    s5 = stage_metrics.get("5_capturing_balanced_with_overlay", {})
    s6 = stage_metrics.get("6_overlay_hidden", {})
    s8 = stage_metrics.get("8_after_stop", {})

    def _pair(a, b):
        return (a, b) if (a is not None and b is not None) else (None, None)

    # Cada lado do comparativo é reportado quando medido; só os deltas
    # exigem os dois lados (nunca se apaga um valor medido porque o outro
    # lado está ausente).
    imp["ram_without_overlay_mb"] = s2.get("ram_avg_mb")
    imp["ram_with_overlay_mb"] = s3.get("ram_avg_mb")
    imp["ram_after_hide_mb"] = s6.get("ram_avg_mb")
    imp["ram_after_stop_mb"] = s8.get("ram_avg_mb")
    if imp["ram_without_overlay_mb"] is not None and imp["ram_with_overlay_mb"] is not None:
        imp["ram_additional_mb"] = round(imp["ram_with_overlay_mb"] - imp["ram_without_overlay_mb"], 2)
    imp["cpu_without_overlay_pct"] = s2.get("cpu_avg_pct")
    imp["cpu_with_overlay_pct"] = s3.get("cpu_avg_pct")
    if imp["cpu_without_overlay_pct"] is not None and imp["cpu_with_overlay_pct"] is not None:
        imp["cpu_additional_pp"] = round(imp["cpu_with_overlay_pct"] - imp["cpu_without_overlay_pct"], 2)
    imp["fps_without_overlay"] = s2.get("capture_fps")
    imp["fps_with_overlay"] = s3.get("capture_fps")
    if (imp["fps_without_overlay"] is not None and imp["fps_with_overlay"] is not None
            and imp["fps_without_overlay"] > 0):
        imp["fps_loss_pct"] = round(((imp["fps_without_overlay"] - imp["fps_with_overlay"]) / imp["fps_without_overlay"]) * 100.0, 2)
    # Balanced (estágios 4 -> 5), quando medidos.
    b_ram = _pair(s4.get("ram_avg_mb"), s5.get("ram_avg_mb"))
    if b_ram[0] is not None:
        imp["balanced_ram_additional_mb"] = round(b_ram[1] - b_ram[0], 2)
    b_cpu = _pair(s4.get("cpu_avg_pct"), s5.get("cpu_avg_pct"))
    if b_cpu[0] is not None:
        imp["balanced_cpu_additional_pp"] = round(b_cpu[1] - b_cpu[0], 2)
    b_fps = _pair(s4.get("capture_fps"), s5.get("capture_fps"))
    if b_fps[0] is not None and b_fps[0] > 0:
        imp["balanced_fps_loss_pct"] = round(((b_fps[0] - b_fps[1]) / b_fps[0]) * 100.0, 2)

    # --- Status: qualquer problema -> partial (§12.4 / tarefa §8). ---
    bm["collection_errors"] = sorted(set(collection_errors))
    diag_missing = (not diag_records) or (not diag_samples)
    if not all_complete or not cycles_verified or diag_missing or bm["collection_errors"]:
        bm["status"] = "partial"
    else:
        bm["status"] = "completed" if mode == "full" else "completed_quick_validation"

    out = Path(args.output)
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text(json.dumps(bm, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("Benchmark gravado em:", out)
    print("Status:", bm["status"])
    print("Modo:", mode)
    print("Ciclos verificados:", f"{len(cycle_results)}/{CYCLES_EXPECTED} (verified={cycles_verified})")
    print("Sessoes abandonadas:", abandoned_sessions)
    print("Resumo de Impacto:", json.dumps(imp, ensure_ascii=False, indent=2))
    if bm["collection_errors"]:
        print("Erros de coleta:", json.dumps(bm["collection_errors"], ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
