import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { OverlayContainer } from "./OverlayContainer";
import { OverlayCapturePanel } from "./OverlayCapturePanel";
import { OverlayHardwarePanel } from "./OverlayHardwarePanel";
import { OverlayResourcePanel } from "./OverlayResourcePanel";
import { OverlayDiagnostics } from "./OverlayDiagnostics";
import { OverlayControls } from "./OverlayControls";
import { OverlaySettings } from "./OverlaySettings";
import { OverlayPreview } from "./OverlayPreview";
import { defaultOverlayAppearance } from "./overlayTypes";
import type {
  OverlayCaptureMetricsView,
  OverlayDiagnosticsView,
  OverlayResourceView,
  OverlaySessionView,
} from "./overlayTypes";

const capture: OverlayCaptureMetricsView = {
  sourceTitle: "Nexa Test Window",
  sourceWindowId: "win-1",
  requestedProfile: "balanced",
  effectiveProfile: "low",
  captureFps: 30,
  processingFps: 15,
  previewFps: 10,
  latencyMs: 2.3,
  frameAgeMs: 34,
  bufferUsage: 1,
  bufferCapacity: 3,
};

const hardware = {
  cpuModel: "Intel Core i7-11800H",
  cpuPercent: 18,
  gpuModel: "NVIDIA GTX 1650",
  gpuPercent: 24,
  ramUsedMb: 6554,
  ramTotalMb: 8192,
  ramPercent: 80,
  vramUsedMb: 1229,
  vramTotalMb: 4096,
  vramPercent: 30,
};

const resource: OverlayResourceView = {
  requestedProfile: "balanced",
  effectiveProfile: "low",
  pressure: "CONSTRAINED",
  overlayRefreshHz: 2,
  telemetry: "AVAILABLE",
  captureState: "ACTIVE",
  visionEngine: "DISABLED",
  alert: "Perfil reduzido para preservar recursos.",
};

const session: OverlaySessionView = {
  sessionId: "overlay-1234567890",
  generation: 2,
  windowId: "win-1",
  windowTitle: "Nexa Test Window",
  captureSessionId: "capture-1",
  createdAt: "2026-12-09T10:00:00-03:00",
  state: "VISIBLE",
};

const diagnostics: OverlayDiagnosticsView = {
  state: "VISIBLE",
  sessionSummary: "overlay-1… · gen 2",
  telemetry: "AVAILABLE",
  snapshotAgeMs: 480,
  discardedEvents: 3,
  lastError: null,
  monitor: "Monitor 1 (principal)",
  dpiScale: 1,
  effectiveRefreshHz: 2,
};

describe("OverlayCapturePanel", () => {
  it("exibe as métricas da captura", () => {
    render(<OverlayCapturePanel metrics={capture} />);
    expect(screen.getByText("Nexa Test Window")).toBeInTheDocument();
    expect(screen.getByText("30.0")).toBeInTheDocument();
    expect(screen.getByText("15.0")).toBeInTheDocument();
    expect(screen.getByText("1/3")).toBeInTheDocument();
  });

  it("exibe N/D para métrica indisponível, nunca 0%", () => {
    render(
      <OverlayCapturePanel
        metrics={{ ...capture, captureFps: null, processingFps: null, bufferUsage: null }}
      />,
    );
    const nd = screen.getAllByText("N/D");
    expect(nd.length).toBeGreaterThanOrEqual(3);
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
    expect(screen.queryByText("0.0")).not.toBeInTheDocument();
  });
});

describe("OverlayHardwarePanel", () => {
  it("exibe CPU, GPU, RAM e VRAM", () => {
    render(<OverlayHardwarePanel hardware={hardware} />);
    expect(screen.getByText("Intel Core i7-11800H")).toBeInTheDocument();
    expect(screen.getByText("NVIDIA GTX 1650")).toBeInTheDocument();
    expect(screen.getByText("6.4 / 8.0 GB")).toBeInTheDocument();
    expect(screen.getByText("1.2 / 4.0 GB")).toBeInTheDocument();
  });

  it("exibe N/D quando a telemetria de hardware está indisponível", () => {
    render(
      <OverlayHardwarePanel
        hardware={{
          cpuModel: null,
          cpuPercent: null,
          gpuModel: null,
          gpuPercent: null,
          ramUsedMb: null,
          ramTotalMb: null,
          ramPercent: null,
          vramUsedMb: null,
          vramTotalMb: null,
          vramPercent: null,
        }}
      />,
    );
    expect(screen.getAllByText("N/D").length).toBeGreaterThanOrEqual(4);
    expect(screen.queryByText("0%")).not.toBeInTheDocument();
  });
});

describe("OverlayResourcePanel", () => {
  it("exibe Vision Engine DISABLED e o alerta de restrição", () => {
    render(<OverlayResourcePanel resource={resource} />);
    expect(screen.getByText("DISABLED")).toBeInTheDocument();
    expect(screen.getByText("Perfil reduzido para preservar recursos.")).toBeInTheDocument();
    expect(screen.getAllByText("Restrita").length).toBeGreaterThanOrEqual(1);
  });

  it("exibe telemetria indisponível sem presumir normalidade", () => {
    render(<OverlayResourcePanel resource={{ ...resource, telemetry: "UNAVAILABLE" }} />);
    expect(screen.getByText("Indisponível")).toBeInTheDocument();
  });
});

describe("OverlayDiagnostics", () => {
  it("exibe estado, idade do snapshot, eventos descartados e DPI", () => {
    render(<OverlayDiagnostics diagnostics={diagnostics} />);
    expect(screen.getByText("Visível")).toBeInTheDocument();
    expect(screen.getByText("480.0 ms")).toBeInTheDocument();
    expect(screen.getByText("3")).toBeInTheDocument();
    expect(screen.getByText("1.00×")).toBeInTheDocument();
    expect(
      screen.getByText(/Detalhes completos dos erros ficam na janela principal/),
    ).toBeInTheDocument();
  });

  it("exibe N/D para o último erro quando não há erro", () => {
    render(<OverlayDiagnostics diagnostics={diagnostics} />);
    expect(screen.getByText("N/D")).toBeInTheDocument();
  });
});

describe("OverlayControls", () => {
  it("desabilita iniciar sem origem autorizada e habilita ocultar quando visível", () => {
    const onStart = vi.fn();
    render(
      <OverlayControls
        state="VISIBLE"
        mode="informative"
        canStart={false}
        busy={false}
        onStart={onStart}
        onHide={vi.fn()}
        onStop={vi.fn()}
        onModeChange={vi.fn()}
      />,
    );
    expect(screen.getByText("Iniciar overlay")).toBeDisabled();
    expect(screen.getByText("Ocultar")).not.toBeDisabled();
    expect(screen.getByText("Encerrar")).not.toBeDisabled();
  });

  it("chama onStart e alterna para o modo interativo quando visível", () => {
    const onStart = vi.fn();
    const onModeChange = vi.fn();
    render(
      <OverlayControls
        state="VISIBLE"
        mode="informative"
        canStart
        busy={false}
        onStart={onStart}
        onHide={vi.fn()}
        onStop={vi.fn()}
        onModeChange={onModeChange}
      />,
    );
    fireEvent.click(screen.getByText("Iniciar overlay"));
    expect(onStart).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByText("Ativar modo interativo"));
    expect(onModeChange).toHaveBeenCalledWith("interactive");
  });
});

describe("OverlaySettings", () => {
  it("altera tema, opacidade e painéis", () => {
    const onChange = vi.fn();
    const appearance = defaultOverlayAppearance();
    render(<OverlaySettings appearance={appearance} onChange={onChange} />);
    fireEvent.click(screen.getByText("Claro"));
    expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ theme: "light" }));
    fireEvent.change(screen.getByLabelText(/Opacidade dos painéis/), {
      target: { value: "75" },
    });
    expect(onChange).toHaveBeenCalledWith(expect.objectContaining({ opacity: 0.75 }));
  });
});

describe("OverlayPreview", () => {
  it("marca os valores como ilustrativos e não como telemetria real", () => {
    render(<OverlayPreview appearance={defaultOverlayAppearance()} />);
    expect(screen.getByText("VALORES ILUSTRATIVOS")).toBeInTheDocument();
    expect(screen.getByText(/não é telemetria real/)).toBeInTheDocument();
  });
});

describe("OverlayContainer", () => {
  const baseProps = {
    appearance: defaultOverlayAppearance(),
    state: "VISIBLE" as const,
    capture,
    hardware,
    performance: { effectiveRefreshHz: 2, responseLatencyMs: 12 },
    resource,
    session,
    diagnostics,
  };

  it("modo informativo monta cabeçalho e painéis ativos", () => {
    render(<OverlayContainer mode="informative" {...baseProps} />);
    expect(screen.getByText(/NEXA/)).toBeInTheDocument();
    expect(screen.getByText("Capture Monitor")).toBeInTheDocument();
    expect(screen.getByText("Resource Management")).toBeInTheDocument();
    expect(screen.getByText("Authorized Session")).toBeInTheDocument();
  });

  it("modo compacto mostra só sessão, perfil efetivo, FPS processados e alertas", () => {
    render(<OverlayContainer mode="compact" {...baseProps} />);
    expect(screen.queryByText("Capture Monitor")).not.toBeInTheDocument();
    expect(screen.queryByText("Resource Management")).not.toBeInTheDocument();
    expect(screen.getByText("15.0")).toBeInTheDocument();
    expect(screen.getByText("Perfil reduzido para preservar recursos.")).toBeInTheDocument();
  });

  it("modo interativo exibe o aviso de edição", () => {
    render(<OverlayContainer mode="interactive" {...baseProps} />);
    expect(screen.getByText(/Modo interativo:/)).toBeInTheDocument();
  });

  it("respeita os painéis desativados na aparência", () => {
    render(
      <OverlayContainer
        mode="informative"
        {...baseProps}
        appearance={{
          ...defaultOverlayAppearance(),
          panels: {
            capture: false,
            hardware: false,
            resources: false,
            session: true,
            performance: false,
            diagnostics: false,
          },
        }}
      />,
    );
    expect(screen.queryByText("Capture Monitor")).not.toBeInTheDocument();
    expect(screen.getByText("Authorized Session")).toBeInTheDocument();
  });
});
