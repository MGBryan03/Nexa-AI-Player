import { createFileRoute } from "@tanstack/react-router";
import { CapturePage } from "@/capture/capture-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/capture")({
  head: () =>
    pageHead(
      "Central de captura",
      "Fontes visuais, autorização de captura e reprodução local de gravações.",
    ),
  component: CapturePage,
});
