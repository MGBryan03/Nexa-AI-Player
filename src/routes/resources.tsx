import { createFileRoute } from "@tanstack/react-router";
import { ResourcesPage } from "@/pages/ResourcesPage";
import { pageHead } from "@/shared/navigation";

export const Route = createFileRoute("/resources")({
  head: () =>
    pageHead(
      "Recursos",
      "Gerenciamento adaptativo de recursos locais, orçamentos e perfis operacionais do Nexa AI Player.",
    ),
  component: ResourcesPage,
});