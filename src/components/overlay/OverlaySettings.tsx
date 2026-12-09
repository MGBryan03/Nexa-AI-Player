import { OVERLAY_ANCHOR_LABELS } from "./overlayTypes";
import type { OverlayAnchor, OverlayAppearance, OverlayTheme } from "./overlayTypes";
import { cn } from "@/lib/utils";

/**
 * Fase 09 — configurações visuais do overlay (PDF, seção 15).
 *
 * Tema, opacidade, escala, posição e painéis. Configuração independente
 * do overlay: personalizar a interface não modifica as configurações da
 * captura. As preferências visuais são persistidas; a autorização de
 * captura nunca é salva como preferência permanente.
 */
export function OverlaySettings({
  appearance,
  onChange,
  disabled,
}: {
  appearance: OverlayAppearance;
  onChange: (next: OverlayAppearance) => void;
  disabled?: boolean;
}) {
  const set = <K extends keyof OverlayAppearance>(key: K, value: OverlayAppearance[K]) =>
    onChange({ ...appearance, [key]: value });
  const setPanel = (key: keyof OverlayAppearance["panels"], value: boolean) =>
    onChange({ ...appearance, panels: { ...appearance.panels, [key]: value } });

  return (
    <div className="space-y-4 text-xs">
      <div className="space-y-2">
        <p className="font-medium text-foreground">Tema</p>
        <div className="flex gap-1.5" role="radiogroup" aria-label="Tema do overlay">
          {(["dark", "light"] as OverlayTheme[]).map((theme) => (
            <button
              key={theme}
              type="button"
              role="radio"
              aria-checked={appearance.theme === theme}
              disabled={disabled}
              onClick={() => set("theme", theme)}
              className={cn(
                "rounded-md border px-3 py-2 text-xs transition",
                appearance.theme === theme
                  ? "border-primary bg-primary/15 font-medium text-foreground"
                  : "border-border bg-background/60 text-muted-foreground hover:bg-muted/50 hover:text-foreground",
              )}
            >
              {theme === "dark" ? "Escuro" : "Claro"}
            </button>
          ))}
        </div>
      </div>

      <div className="space-y-2">
        <label
          htmlFor="overlay-opacity"
          className="flex justify-between font-medium text-foreground"
        >
          <span>Opacidade dos painéis</span>
          <span className="font-mono">{Math.round(appearance.opacity * 100)}%</span>
        </label>
        <input
          id="overlay-opacity"
          type="range"
          min={50}
          max={100}
          step={5}
          value={Math.round(appearance.opacity * 100)}
          disabled={disabled}
          onChange={(e) => set("opacity", Number(e.target.value) / 100)}
          className="w-full"
        />
      </div>

      <div className="space-y-2">
        <label htmlFor="overlay-scale" className="flex justify-between font-medium text-foreground">
          <span>Escala visual</span>
          <span className="font-mono">{Math.round(appearance.scale * 100)}%</span>
        </label>
        <input
          id="overlay-scale"
          type="range"
          min={75}
          max={150}
          step={5}
          value={Math.round(appearance.scale * 100)}
          disabled={disabled}
          onChange={(e) => set("scale", Number(e.target.value) / 100)}
          className="w-full"
        />
      </div>

      <div className="space-y-2">
        <label htmlFor="overlay-anchor" className="font-medium text-foreground">
          Posição (âncora)
        </label>
        <select
          id="overlay-anchor"
          value={appearance.anchor}
          disabled={disabled}
          onChange={(e) => set("anchor", e.target.value as OverlayAnchor)}
          className="w-full rounded-md border border-border bg-background px-2 py-2 text-xs text-foreground"
        >
          {(Object.keys(OVERLAY_ANCHOR_LABELS) as OverlayAnchor[]).map((anchor) => (
            <option key={anchor} value={anchor}>
              {OVERLAY_ANCHOR_LABELS[anchor]}
            </option>
          ))}
        </select>
      </div>

      <div className="space-y-2">
        <label
          htmlFor="overlay-margin"
          className="flex justify-between font-medium text-foreground"
        >
          <span>Margem</span>
          <span className="font-mono">{appearance.marginPx} px</span>
        </label>
        <input
          id="overlay-margin"
          type="range"
          min={0}
          max={48}
          step={4}
          value={appearance.marginPx}
          disabled={disabled}
          onChange={(e) => set("marginPx", Number(e.target.value))}
          className="w-full"
        />
      </div>

      <div className="space-y-2">
        <p className="font-medium text-foreground">Painéis ativos</p>
        <div className="grid grid-cols-2 gap-1.5">
          {(
            [
              ["capture", "Captura"],
              ["hardware", "Hardware"],
              ["resources", "Recursos"],
              ["session", "Sessão"],
              ["performance", "Desempenho"],
              ["diagnostics", "Diagnóstico"],
            ] as [keyof OverlayAppearance["panels"], string][]
          ).map(([key, label]) => (
            <label
              key={key}
              className="flex items-center gap-2 rounded-md border border-border bg-background/60 px-2 py-1.5 text-xs text-muted-foreground"
            >
              <input
                type="checkbox"
                checked={appearance.panels[key]}
                disabled={disabled}
                onChange={(e) => setPanel(key, e.target.checked)}
              />
              {label}
            </label>
          ))}
        </div>
        <p className="text-[11px] leading-relaxed text-muted-foreground">
          Painel de diagnóstico desativado por padrão; ative-o apenas quando precisar acompanhar o
          estado do overlay na janela flutuante.
        </p>
      </div>
    </div>
  );
}
