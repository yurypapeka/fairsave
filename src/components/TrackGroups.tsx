// Группы VIDEO и AUDIO. Заголовок группы — сам выключатель, внутри радиокнопки; снять обе нельзя.
// Качество — списком в заголовке VIDEO, под ним кодеки этого качества; у звука язык — таким же
// списком в заголовке AUDIO, под ним дорожки языка. Все строки — 32 px, выбор строки ничего не двигает.
import { Checkbox, Radio, Tooltip } from "@mantine/core";
import type { ReactNode } from "react";
import { useFmt } from "../lib/format";
import { audioRowView, bestAvailableHint, videoRowView } from "../lib/labels";
import { useI18n } from "../i18n";
import { type Form, groupLocked } from "../state/form";
import { audioFor, downloadId, findVariant, visibleAudio } from "../state/selection";
import type { Actions } from "../state/store";
import { trimShare } from "../state/trim";
import { AiBadge, ConvertBadge, PlainBadge } from "./Badges";
import { FormatRow } from "./FormatRow";
import { LanguageSelect, QualitySelect } from "./HeaderSelect";
import { LinkButton } from "./LinkButton";
import classes from "./TrackGroups.module.css";

/**
 * Заголовок — сам выключатель: флажок 16 px слева от «VIDEO» на одной вертикали с радиокнопками
 * строк. select — список справа, у включённой группы.
 */
function Group({
  form,
  kind,
  actions,
  select,
  children,
}: {
  form: Form;
  kind: "video" | "audio";
  actions: Actions;
  select: ReactNode;
  children: ReactNode;
}) {
  const { t } = useI18n();
  const on = kind === "video" ? form.sel.videoOn : form.sel.audioOn;
  const locked = groupLocked(form, kind);
  return (
    <section className={classes.group}>
      <div className={classes.header}>
        <Tooltip label={t("group.needOne")} disabled={!locked} position="top-start">
          <Checkbox
            classNames={{
              root: classes.toggleRoot,
              body: classes.toggleBody,
              label: classes.toggleLabel,
              input: classes.toggleInput,
            }}
            label={t(kind === "video" ? "group.video" : "group.audio")}
            checked={on}
            disabled={locked}
            onChange={(e) => actions.dispatch({ type: `toggle_${kind}`, on: e.currentTarget.checked })}
          />
        </Tooltip>
        {on && select}
      </div>
      {on && <div className={classes.nested}>{children}</div>}
    </section>
  );
}

export function VideoGroup({ form, actions }: { form: Form; actions: Actions }) {
  const fmt = useFmt();
  const { ladder, sel } = form;
  const index = findVariant(ladder, sel.video)?.rowIndex ?? 0;
  const row = ladder.video[index];
  const share = trimShare(form.trim, form.media.duration);

  return (
    <Group
      form={form}
      kind="video"
      actions={actions}
      select={
        <QualitySelect
          rows={ladder.video}
          value={index}
          onChange={(i) => actions.dispatch({ type: "select_quality", index: i })}
        />
      }
    >
      <Radio.Group value={sel.video} onChange={(id) => actions.dispatch({ type: "select_variant", formatId: id })}>
        <div className={classes.rows}>
          {row.variants.map((v) => {
            // DRM у конвертации — её исходника: качается он
            const view = videoRowView(v, row, form.drmFailed.includes(downloadId(v)), share, fmt);
            return (
              <FormatRow
                key={v.format_id}
                id={v.format_id}
                selected={v.format_id === sel.video}
                view={view}
                badges={
                  <>
                    {view.upscaled && <AiBadge />}
                    {view.convertHint && <ConvertBadge hint={view.convertHint} />}
                  </>
                }
              />
            );
          })}
        </div>
      </Radio.Group>
    </Group>
  );
}

export function AudioGroup({ form, actions }: { form: Form; actions: Actions }) {
  const fmt = useFmt();
  const { t } = fmt;
  const { sel } = form;
  const all = audioFor(form.ladder, sel);
  const { language, rows, hidden } = visibleAudio(all, sel.audio, form.moreAudio);
  const share = trimShare(form.trim, form.media.duration);

  return (
    <Group
      form={form}
      kind="audio"
      actions={actions}
      select={
        language !== null && (
          <LanguageSelect
            rows={all}
            value={language}
            onChange={(code) => actions.dispatch({ type: "select_language", code })}
          />
        )
      }
    >
      <Radio.Group value={sel.audio} onChange={(id) => actions.dispatch({ type: "select_audio", formatId: id })}>
        <div className={classes.rows}>
          {rows.map((r) => {
            const view = audioRowView(r, form.drmFailed.includes(r.format_id), share, fmt);
            return (
              <FormatRow
                key={r.format_id}
                id={r.format_id}
                selected={r.format_id === sel.audio}
                view={view}
                badges={view.channels && <PlainBadge>{view.channels}</PlainBadge>}
              />
            );
          })}
        </div>
      </Radio.Group>
      {hidden > 0 && (
        <LinkButton className={classes.more} onClick={() => actions.dispatch({ type: "toggle_more_audio" })}>
          {form.moreAudio ? t("group.less") : t("group.more", { n: hidden })}
        </LinkButton>
      )}
    </Group>
  );
}

/**
 * Прямая ссылка на файл — выбирать нечего, поэтому простая строка «Лучшее доступное ·
 * Сайт отдаёт один файл» посередине пустоты между шапкой и «Скачать», по вертикали и по горизонтали.
 */
export function BestAvailable({ sourceCount }: { sourceCount: number }) {
  const i18n = useI18n();
  return (
    <section className={classes.bestAvailable}>
      <p className={classes.single}>
        <span className={classes.singleTitle}>{i18n.t("best.available")}</span>
        <span className={classes.singleHint}>
          {" · "}
          {bestAvailableHint(i18n, sourceCount)}
        </span>
      </p>
    </section>
  );
}
