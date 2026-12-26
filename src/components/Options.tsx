// Субтитры (один список: «Субтитры» — плейсхолдер, сброс — крестиком) и SponsorBlock. Отрезку
// субтитры и метки режет бэкенд (section.rs); вырезать вставки из отрезка нельзя до smart-cut —
// переключатель выключен, почему — строкой под ним.
import { Select } from "@mantine/core";
import { IconBadgeCc } from "@tabler/icons-react";
import { useMemo } from "react";
import { languageName, useI18n } from "../i18n";
import { useSettings } from "../lib/settings";
import { type Form, sponsorsInRange, sponsorWholeOnly, subtitleKey, subtitlesNeedVideo } from "../state/form";
import type { Actions } from "../state/store";
import { SwitchRow } from "./SwitchRow";
import classes from "./Options.module.css";

export function Options({ form, actions }: { form: Form; actions: Actions }) {
  const { t, lang } = useI18n();
  const settings = useSettings();
  const { media } = form;
  const subs = media.subtitles;
  const segments = media.sponsor_segments;

  const subsData = useMemo(
    () =>
      subs.map((s) => {
        const name = languageName(s.lang, lang, s.name);
        return { value: subtitleKey(s), label: s.auto ? t("opt.subtitlesAuto", { name }) : name };
      }),
    [subs, lang, t],
  );

  if (!subs.length && !segments.length) return null;
  // Субтитры встраиваются в видео: только звук — список выключен, почему — строкой под
  // ним (выбор помним: включили видео — вернулись). «Лучшее доступное» — видео.
  const subsOff = subtitlesNeedVideo(form);
  // Число — вставок, что попадут в файл: у отрезка — задевающих его. Нет таких —
  // переключатель выключен, «(0)» говорит почему
  const inRange = sponsorsInRange(form).length;
  const wholeOnly = sponsorWholeOnly(form, settings.sponsorMode);
  const sponsorOff = wholeOnly || inRange === 0;

  return (
    <section className={classes.root}>
      {subs.length > 0 && (
        <div className={classes.field}>
          <Select
            className={classes.select}
            data={subsData}
            placeholder={t("opt.subtitles")}
            aria-label={t("opt.subtitles")}
            leftSection={<IconBadgeCc size={16} stroke={1.6} />}
            clearable
            // Крестик у Mantine скрыт от клавиатуры и чтеца экрана, а другого «без субтитров» здесь нет
            clearButtonProps={{ tabIndex: 0, "aria-hidden": false, "aria-label": t("opt.subtitlesClear") }}
            disabled={subsOff}
            value={!subsOff && form.subsOn && form.subsKey ? form.subsKey : null}
            searchable={subsData.length > 8}
            maxDropdownHeight={260}
            onChange={(v) => {
              if (v) actions.dispatch({ type: "set_subs", key: v });
              else actions.dispatch({ type: "toggle_subs", on: false });
            }}
          />
          {subsOff && <span className={classes.description}>{t("opt.subtitlesNeedVideo")}</span>}
        </div>
      )}
      {segments.length > 0 && (
        <SwitchRow
          className={classes.sponsor}
          label={`${t(settings.sponsorMode === "remove" ? "opt.sponsorRemove" : "opt.sponsorMark")} (${inRange})`}
          description={wholeOnly && t("opt.wholeOnly")}
          disabled={sponsorOff}
          checked={form.sponsorOn && !sponsorOff}
          onChange={(on) => actions.dispatch({ type: "toggle_sponsor", on })}
        />
      )}
    </section>
  );
}
