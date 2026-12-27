import type { Plugin } from "vite";

export interface BundledLicenses {
  app: { license: string; url: string; text: string };
  /** texts — номера в общем списке: одинаковые тексты лежат один раз */
  libraries: { name: string; version: string; license: string; url: string; texts: number[] }[];
  texts: string[];
}

export function cargoTargets(triple: string): string[];
/** Без targets — для этой машины. */
export function collect(targets?: string[]): BundledLicenses;
export function licenses(): Plugin;
