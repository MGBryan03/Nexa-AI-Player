import { toast } from "sonner";
import { useAppStore } from "@/stores/app-store";
export function handleError(error: unknown, source = "interface") {
  const message = error instanceof Error ? error.message : "Não foi possível concluir a operação.";
  toast.error(message);
  useAppStore.getState().log(message, "ERROR", source);
}
