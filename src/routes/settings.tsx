import { createFileRoute } from "@tanstack/react-router";
import { SettingsPage } from "@/settings/settings-page";
import { pageHead } from "@/shared/navigation";
export const Route = createFileRoute("/settings")({
  head: () =>
    pageHead(
      "Configurações",
      "Perfis de desempenho, preferências locais e segurança do Nexa AI Player.",
    ),
  component: SettingsPage,
});
