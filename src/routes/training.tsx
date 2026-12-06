import { createFileRoute } from "@tanstack/react-router";
import { TrainingPage } from "@/training/training-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/training")({
  head: () =>
    pageHead(
      "Ambiente de treinamento",
      "Registro local de cenários e parâmetros de recompensas para o simulador próprio.",
    ),
  component: TrainingPage,
});
