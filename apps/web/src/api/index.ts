import { httpApi } from "./http";
import type { VanGoghApi } from "./types";

export const api: VanGoghApi = httpApi;

export * from "./types";
