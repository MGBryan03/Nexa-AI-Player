import { createFileRoute } from "@tanstack/react-router";
import { AgentsPage } from "@/agents/agents-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/agents")({
  head: () =>
    pageHead(
      "Central de agentes",
      "Registro de agentes, estratégias e interrupção de emergência no Nexa AI Player.",
    ),
  component: AgentsPage,
});
