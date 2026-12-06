import { createFileRoute } from "@tanstack/react-router";
import { MonitoringPage } from "@/telemetry/monitoring-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/monitoring")({
  head: () =>
    pageHead(
      "Monitoramento",
      "Logs estruturados da interface e diagnóstico de serviços locais do Nexa AI Player.",
    ),
  component: MonitoringPage,
});
