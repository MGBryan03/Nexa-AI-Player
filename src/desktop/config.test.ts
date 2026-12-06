// Security configuration checks: no snapshots or styling assertions.
import { describe, expect, it } from "vitest";
import config from "../../src-tauri/tauri.conf.json";
import capability from "../../src-tauri/capabilities/default.json";
describe("Segurança e empacotamento Tauri", () => {
  it("não oferece permissões shell, filesystem genérico ou processos", () => {
    expect(capability.permissions).toEqual([
      "allow-desktop-services",
      "core:event:allow-listen",
      "core:event:allow-unlisten",
    ]);
    expect(JSON.stringify(capability)).not.toMatch(/shell:|fs:|process:/);
  });
  it("restringe acesso nativo à janela principal, sem origens remotas", () => {
    expect(capability.windows).toEqual(["main"]);
    expect("remote" in capability).toBe(false);
  });
  it("instala somente para o usuário atual, sem exigir administrador", () =>
    expect(config.bundle.windows.nsis.installMode).toBe("currentUser"));
  it("usa artefato estático desktop e não o servidor web", () =>
    expect(config.build.frontendDist).toBe("../dist-desktop"));
  it("mantém CSP ativa em desenvolvimento e produção", () => {
    expect(config.app.security.csp).toContain("object-src 'none'");
    expect(config.app.security.devCsp).toContain("object-src 'none'");
    expect(config.app.security.csp).not.toContain("*");
  });
});
