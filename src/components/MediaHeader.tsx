import { Badge, Tooltip } from "@mantine/core";
import { IconAlertTriangle, IconWorld } from "@tabler/icons-react";
import { useRef } from "react";
import type { MediaInfo } from "../lib/contract";
import { useSiteIcon } from "../lib/siteIcon";
import { useTruncated } from "../lib/truncated";
import { useI18n } from "../i18n";
import classes from "./MediaHeader.module.css";

/** Значок сайта; пока он грузится — ничего; нет — глобус. */
function SiteFavicon({ domain }: { domain: MediaInfo["domain"] }) {
  const icon = useSiteIcon(domain);
  if (icon === undefined) return null;
  if (icon === null) return <IconWorld size={16} stroke={1.6} />;
  return <img className={classes.favicon} src={icon} alt="" width={16} height={16} />;
}

/** Шапка ролика: название и значок источника, под ними — пометки «Эфир» и DRM. */
export function MediaHeader({ media }: { media: MediaInfo }) {
  const { t } = useI18n();
  // Полное название — подсказкой, только если две строки его обрезали
  const titleRef = useRef<HTMLHeadingElement>(null);
  const clipped = useTruncated(titleRef, media.title);

  return (
    <header className={classes.root}>
      <div className={classes.titleRow}>
        <Tooltip label={media.title} openDelay={700} position="bottom-start" maw={340} disabled={!clipped}>
          <h1 ref={titleRef} className={classes.title} data-selectable>
            {media.title}
          </h1>
        </Tooltip>
        <Tooltip label={media.domain ?? media.extractor} position="bottom-end">
          <span className={classes.source}>
            <SiteFavicon domain={media.domain} />
          </span>
        </Tooltip>
      </div>
      {media.is_live && (
        <div className={classes.meta}>
          <Badge color="red" variant="filled" size="xs" radius="sm">
            {t("media.live")}
          </Badge>
        </div>
      )}
      {media.has_drm && (
        <div className={classes.drm}>
          <IconAlertTriangle size={13} stroke={2} />
          <span>{t("media.drm")}</span>
        </div>
      )}
    </header>
  );
}
