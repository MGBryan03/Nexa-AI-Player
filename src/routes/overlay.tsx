import { createFileRoute } from "@tanstack/react-router";
import { OverlayPage } from "@/pages/OverlayPage";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/overlay")({
  head: () =>
    pageHead(
      "Overlay Management",
      "Configuração, estado e prévia da janela flutuante de monitoramento do Nexa AI Player.",
    ),
  component: OverlayPage,
});
