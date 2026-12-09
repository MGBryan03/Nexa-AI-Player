import {
  LayoutDashboard,
  ScanLine,
  ScanEye,
  Bot,
  FlaskConical,
  Boxes,
  Activity,
  AppWindow,
  Cpu,
  Layers,
  Settings2,
} from "lucide-react";
export const navigation = [
  {
    to: "/",
    label: "Dashboard",
    icon: LayoutDashboard,
    description: "Visão geral da operação e dos recursos do sistema.",
  },
  {
    to: "/capture",
    label: "Central de captura",
    icon: ScanLine,
    description: "Captura visual da janela autorizada, métricas reais e reprodução local.",
  },
  {
    to: "/vision",
    label: "Visão computacional",
    icon: ScanEye,
    description: "Detecções, modelos de visão e processamento de imagens.",
  },
  {
    to: "/agents",
    label: "Central de agentes",
    icon: Bot,
    description: "Agentes, estratégias e segurança operacional.",
  },
  {
    to: "/training",
    label: "Ambiente de treinamento",
    icon: FlaskConical,
    description: "Cenários, recompensas e sessões de aprendizado.",
  },
  {
    to: "/models",
    label: "Gerenciamento de modelos",
    icon: Boxes,
    description: "Registro local e versionamento de modelos de inteligência artificial.",
  },
  {
    to: "/resources",
    label: "Recursos",
    icon: Cpu,
    description: "Orçamentos de CPU/RAM/VRAM, perfis operacionais e controle adaptativo.",
  },
  {
    to: "/windows",
    label: "Janelas",
    icon: AppWindow,
    description: "Inventário, seleção e acompanhamento de janelas externas no Windows.",
  },
  {
    to: "/overlay",
    label: "Overlay",
    icon: Layers,
    description:
      "Interface flutuante de monitoramento da janela autorizada: estado, layout e controles.",
  },
  {
    to: "/monitoring",
    label: "Monitoramento",
    icon: Activity,
    description: "Eventos da interface e diagnóstico dos serviços locais.",
  },
  {
    to: "/settings",
    label: "Configurações",
    icon: Settings2,
    description: "Preferências locais, desempenho e segurança operacional.",
  },
] as const;
export function pageHead(title: string, description: string) {
  return {
    meta: [
      { title: `${title} | Nexa AI Player` },
      { name: "description", content: description },
      { property: "og:title", content: `${title} | Nexa AI Player` },
      { property: "og:description", content: description },
      { property: "og:type", content: "website" },
      { name: "twitter:card", content: "summary_large_image" },
    ],
  };
}
