import { createRoot } from "react-dom/client";
import { RouterProvider } from "@tanstack/react-router";
import { getRouter } from "../src/router";
import "../src/styles.css";
const root = document.getElementById("root");
if (!root) throw new Error("Elemento raiz desktop ausente.");
createRoot(root).render(<RouterProvider router={getRouter()} />);
