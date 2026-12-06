import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { z } from "zod";
import { useAppStore } from "@/stores/app-store";
import { useLocalRegistry } from "./local-registry";

const schema = z.object({ id: z.string(), value: z.number() });
describe("Catálogo local com confirmação de gravação", () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    useAppStore.setState({ hydrated: true });
  });
  it("duas alterações concorrentes usam o último estado confirmado", async () => {
    const { result, unmount } = renderHook(() => useLocalRegistry("models", schema));
    await waitFor(() => expect(result.current.ready).toBe(true));
    await act(async () => {
      await Promise.all([
        result.current.save((items) => [...items, { id: "a", value: 1 }]),
        result.current.save((items) => [...items, { id: "b", value: 2 }]),
      ]);
    });
    expect(result.current.items.map((i) => i.id)).toEqual(["a", "b"]);
    unmount();
    const reload = renderHook(() => useLocalRegistry("models", schema));
    await waitFor(() =>
      expect(reload.result.current.items).toEqual([
        { id: "a", value: 1 },
        { id: "b", value: 2 },
      ]),
    );
  });
  it("não altera o catálogo quando o disco falha e permite tentar novamente", async () => {
    const { result } = renderHook(() => useLocalRegistry("models", schema));
    await waitFor(() => expect(result.current.ready).toBe(true));
    const spy = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("QuotaExceeded");
    });
    await act(async () => {
      await expect(result.current.save([{ id: "a", value: 1 }])).rejects.toThrow("QuotaExceeded");
    });
    expect(result.current.items).toEqual([]);
    spy.mockRestore();
    await act(async () => {
      await result.current.save([{ id: "a", value: 1 }]);
    });
    expect(result.current.items).toEqual([{ id: "a", value: 1 }]);
  });
  it("rejeita gravação antes da hidratação", async () => {
    useAppStore.setState({ hydrated: false });
    const { result } = renderHook(() => useLocalRegistry("models", schema));
    await expect(result.current.save([])).rejects.toThrow("inicializado");
    expect(localStorage.getItem("nexa:models")).toBeNull();
  });
});
