import { createFileRoute } from "@tanstack/react-router";
import { VisionPage } from "@/vision/vision-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/vision")({
  head: () =>
    pageHead(
      "Visão computacional",
      "Objetos, marcações ilustrativas e configuração de inferência local.",
    ),
  component: VisionPage,
});
