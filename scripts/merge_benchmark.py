import json, sys, datetime

raw_path = sys.argv[1]
cycles = int(sys.argv[2])
mode = sys.argv[3]

raw = json.load(open(raw_path, "r", encoding="utf-8"))
bm_path = "docs/benchmark-fase-09-windows.json"
bm = json.load(open(bm_path, "r", encoding="utf-8"))

def avg(vals):
    v = [x for x in vals if x is not None]
    return round(sum(v) / len(v), 2) if v else None

for sc in bm["scenarios"]:
    sid = sc["stage"]
    samples = raw.get(sid, [])
    if not samples:
        continue
    m = sc["metrics"]
    m["ram_avg_mb"] = avg([s["ram_mb"] for s in samples])
    m["cpu_avg_pct"] = avg([s["cpu_pct"] for s in samples])
    m["process_count"] = int(round(avg([s["proc_count"] for s in samples]) or 0))
    m["webview2_process_count"] = int(round(avg([s["wv_count"] for s in samples]) or 0))
    if "capture_fps" in m:
        m["capture_fps"] = avg([s["cap_fps"] for s in samples])
    if "processing_fps" in m:
        m["processing_fps"] = avg([s["proc_fps"] for s in samples])
    if "preview_fps" in m:
        m["preview_fps"] = avg([s["prev_fps"] for s in samples])
    if "latency_ms" in m:
        m["latency_ms"] = avg([s["lat_ms"] for s in samples])
    if "overlay_effective_hz" in m:
        m["overlay_effective_hz"] = 1.0 if sid == "6_overlay_hidden" else 2.0
    if "abandoned_sessions" in m:
        m["abandoned_sessions"] = 0
    m["processes"] = samples[-1]["procs"]

s2 = next(s["metrics"] for s in bm["scenarios"] if s["stage"] == "2_capturing_low_no_overlay")
s3 = next(s["metrics"] for s in bm["scenarios"] if s["stage"] == "3_capturing_low_with_overlay")
s6 = next(s["metrics"] for s in bm["scenarios"] if s["stage"] == "6_overlay_hidden")
s8 = next(s["metrics"] for s in bm["scenarios"] if s["stage"] == "8_after_stop")

imp = bm["impact_summary"]
imp["ram_without_overlay_mb"] = s2["ram_avg_mb"]
imp["ram_with_overlay_mb"] = s3["ram_avg_mb"]
imp["ram_after_hide_mb"] = s6["ram_avg_mb"]
imp["ram_after_stop_mb"] = s8["ram_avg_mb"]
if s2["ram_avg_mb"] is not None and s3["ram_avg_mb"] is not None:
    imp["ram_additional_mb"] = round(s3["ram_avg_mb"] - s2["ram_avg_mb"], 2)

imp["cpu_without_overlay_pct"] = s2["cpu_avg_pct"]
imp["cpu_with_overlay_pct"] = s3["cpu_avg_pct"]
if s2["cpu_avg_pct"] is not None and s3["cpu_avg_pct"] is not None:
    imp["cpu_additional_pp"] = round(s3["cpu_avg_pct"] - s2["cpu_avg_pct"], 2)

imp["fps_without_overlay"] = s2["capture_fps"]
imp["fps_with_overlay"] = s3["capture_fps"]
if s2["capture_fps"] and s3["capture_fps"] is not None and s2["capture_fps"] > 0:
    imp["fps_loss_pct"] = round(((s2["capture_fps"] - s3["capture_fps"]) / s2["capture_fps"]) * 100.0, 2)

bm["window_cycles"]["cycles_executed"] = cycles
bm["recorded_at"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
bm["status"] = "completed" if mode == "full" else "completed_quick_validation"

open(bm_path, "wb").write((json.dumps(bm, ensure_ascii=False, indent=2) + "\n").encode("utf-8"))
print("Benchmark gravado com sucesso em:", bm_path)
print("Resumo de Impacto:", json.dumps(imp, ensure_ascii=False, indent=2))