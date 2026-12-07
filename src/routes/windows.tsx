import { createFileRoute } from "@tanstack/react-router";
import { WindowsPage } from "@/pages/WindowsPage";
import { pageHead } from "@/shared/navigation";

export const Route = createFileRoute("/windows")({
  head: () =>
    pageHead(
      "Janelas",
      "Gerenciamento inteligente de janelas externas no Windows: inventário, seleção, acompanhamento e diagnósticos do Nexa AI Player.",
    ),
  component: WindowsPage,
});
