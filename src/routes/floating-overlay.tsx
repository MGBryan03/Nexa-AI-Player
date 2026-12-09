import { createFileRoute } from "@tanstack/react-router";
import { FloatingOverlayPage } from "@/pages/FloatingOverlayPage";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/floating-overlay")({
  head: () =>
    pageHead(
      "Overlay flutuante",
      "Janela flutuante de monitoramento do Nexa AI Player — somente a interface do overlay.",
    ),
  component: FloatingOverlayPage,
});
