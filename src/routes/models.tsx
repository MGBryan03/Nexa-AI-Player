import { createFileRoute } from "@tanstack/react-router";
import { ModelsPage } from "@/models/models-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/models")({
  head: () =>
    pageHead(
      "Gerenciamento de modelos",
      "Catálogo local de modelos, versões e importação de metadados ONNX e PyTorch.",
    ),
  component: ModelsPage,
});
