// Строка формата — кодек качества или дорожка звука: подпись со значками, битрейт, размер, ⓘ.
import { Radio, Tooltip } from "@mantine/core";
import { IconInfoCircle } from "@tabler/icons-react";
import type { ReactNode } from "react";
import type { RowView } from "../lib/labels";
import { DrmBadge } from "./Badges";
import classes from "./FormatRow.module.css";

/**
 * Кнопка-радио (Radio.Card) лежит под строкой во всю её площадь, а видимое содержимое — над ней и
 * пропускает клики насквозь; мышь ловят только значки с подсказкой.
 */
export function FormatRow({
  id,
  selected,
  view,
  badges,
}: {
  id: string;
  selected: boolean;
  view: RowView;
  badges?: ReactNode;
}) {
  return (
    <div className={classes.rowWrap} data-selected={selected || undefined}>
      <Radio.Card value={id} className={classes.hit} radius={8} aria-label={view.ariaLabel} />
      <div className={classes.row} aria-hidden>
        <Radio.Indicator size="xs" checked={selected} className={classes.indicator} />
        <span className={classes.labelCol}>
          <span className={classes.label}>{view.label}</span>
          {badges}
          {view.drm && <DrmBadge />}
        </span>
        {view.bitrate && <span className={classes.bitrate}>{view.bitrate}</span>}
        <span className={classes.size}>{view.size}</span>
        <span className={classes.infoSlot}>
          {view.info && (
            <Tooltip
              label={<span className={classes.infoTip}>{view.info}</span>}
              position="top-end"
              openDelay={120}
              multiline
              maw={270}
            >
              <span className={classes.info}>
                <IconInfoCircle size={14} stroke={1.6} />
              </span>
            </Tooltip>
          )}
        </span>
      </div>
    </div>
  );
}
