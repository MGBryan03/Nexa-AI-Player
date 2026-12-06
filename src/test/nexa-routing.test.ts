import { QueryClient } from "@tanstack/react-query";
import { createRouter } from "@tanstack/react-router";
import { describe, expect, it } from "vitest";
import { routeTree } from "@/routeTree.gen";
describe("Páginas operacionais", () => {
  for (const path of [
    "/",
    "/capture",
    "/vision",
    "/agents",
    "/training",
    "/models",
    "/monitoring",
    "/settings",
  ]) {
    it(`resolve ${path}`, () => {
      const router = createRouter({ routeTree, context: { queryClient: new QueryClient() } });
      expect(router.matchRoutes(path).at(-1)?.routeId).toBe(path);
    });
  }
});
