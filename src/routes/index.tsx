import { createFileRoute } from "@tanstack/react-router";
import { Dashboard } from "@/components/nexa/dashboard";
import { pageHead } from "@/shared/navigation";

// The home route ships no og:image, so serve-time hosting can inject the
// project's social preview (explicit og:image or latest screenshot).
export const Route = createFileRoute("/")({
  head: () =>
    pageHead(
      "Dashboard",
      "Status operacional, recursos e eventos do Nexa AI Player. Metas de desempenho e serviços locais claramente identificados.",
    ),
  component: Dashboard,
});
