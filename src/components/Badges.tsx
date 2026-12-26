// Значки форматов: HDR, AI-апскейл, конвертация, замок DRM, каналы звука. Для чтеца экрана то же —
// в подписи строки или списка.
import { Badge, Tooltip } from "@mantine/core";
import { IconLock } from "@tabler/icons-react";
import type { ReactNode } from "react";
import { BADGE_AI, BADGE_CONVERT } from "../lib/labels";
import { useI18n } from "../i18n";
import classes from "./Badges.module.css";

function HintBadge({ kind, hint, children }: { kind: "ai" | "convert" | "drm"; hint: string; children: ReactNode }) {
  return (
    <Tooltip label={hint}>
      <span className={classes.badge} data-kind={kind}>
        {children}
      </span>
    </Tooltip>
  );
}

export function HdrBadge() {
  return (
    <Badge className={classes.badge} color="accent" variant="light">
      HDR
    </Badge>
  );
}

export function AiBadge() {
  const { t } = useI18n();
  return (
    <HintBadge kind="ai" hint={t("hint.upscaled")}>
      {BADGE_AI}
    </HintBadge>
  );
}

export function ConvertBadge({ hint }: { hint: string }) {
  return (
    <HintBadge kind="convert" hint={hint}>
      {BADGE_CONVERT}
    </HintBadge>
  );
}

/** Замок: формат уже упал с DRM (Form.drmFailed) */
export function DrmBadge() {
  const { t } = useI18n();
  return (
    <HintBadge kind="drm" hint={t("badge.drm")}>
      <IconLock size={10} stroke={2.2} />
    </HintBadge>
  );
}

/** Значок без подсказки — каналы звука */
export function PlainBadge({ children }: { children: ReactNode }) {
  return (
    <span className={classes.badge} data-kind="plain">
      {children}
    </span>
  );
}
