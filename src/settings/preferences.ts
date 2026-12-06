import { z } from "zod";
import { localEndpointSchema } from "@/types/contracts";
export const preferencesSchema = z.object({
  endpoint: localEndpointSchema,
  mode: z.enum([
    "observation",
    "recordings",
    "diagnostic",
    "simulation",
    "training",
    "evaluation",
    "autonomous",
  ]),
});
