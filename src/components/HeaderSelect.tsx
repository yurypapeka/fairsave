// Списки в заголовках групп: качество у VIDEO и язык у AUDIO, одной ширины.
import { CheckIcon, Combobox, InputBase, ScrollArea, Select, useCombobox } from "@mantine/core";
import { type CSSProperties, Fragment, type ReactNode, type Ref, useMemo, useRef, useState } from "react";
import type { AudioRow, VideoRow } from "../lib/contract";
import { BADGE_AI, resolutionLabel, shortLanguageCode } from "../lib/labels";
import { useResizeObserver } from "../lib/resize";
import { UNDETERMINED, audioLanguages } from "../state/selection";
import type { Form } from "../state/form";
import { languageName, useI18n } from "../i18n";
import { AiBadge, HdrBadge } from "./Badges";
import classes from "./HeaderSelect.module.css";

/** Наибольшая высота раскрытого списка — одна у качества и у языка звука */
const DROPDOWN_HEIGHT = 280;

/**
 * Прокрутка списка — как у Select Mantine (OptionsDropdown): полоса прокрутки шириной в отступ
 * списка и место под неё справа, а у самого списка справа отступа нет (data-composed у
 * Combobox.Dropdown). Та же — у невидимого двойника, который список мерит (HeaderSelectWidth).
 */
const LIST_SCROLL = {
  mah: DROPDOWN_HEIGHT,
  type: "scroll",
  scrollbarSize: "var(--combobox-padding)",
  offsetScrollbars: "y",
} as const;

/** Качество: название и значки HDR и AI. Замок DRM — у кодека: отказ был у формата, а не у качества. */
function QualityLabel({ row }: { row: VideoRow }) {
  return (
    <span className={classes.quality}>
      <span className={classes.qualityText}>{resolutionLabel(row)}</span>
      {row.hdr && <HdrBadge />}
      {row.upscaled && <AiBadge />}
    </span>
  );
}

/** Качество одной строкой: «3840×2160 60p HDR» — чтецу экрана и ключом замера ширины. */
const qualityText = (row: VideoRow) =>
  [resolutionLabel(row), row.hdr && "HDR", row.upscaled && BADGE_AI].filter(Boolean).join(" ");

/**
 * Значки видны и в самом поле, а Select Mantine показывает в нём только текст, поэтому это его же
 * основа — Combobox с кнопкой InputBase (mantine.dev/combobox/?e=SelectOptionComponent). Размер,
 * скругление, шеврон, галочка и клавиши — как у Select языка звука рядом.
 */
export function QualitySelect({
  rows,
  value,
  onChange,
}: {
  rows: VideoRow[];
  value: number;
  onChange: (index: number) => void;
}) {
  const { t } = useI18n();
  const combobox = useCombobox({
    onDropdownOpen: () => combobox.updateSelectedOptionIndex("active", { scrollIntoView: true }),
    onDropdownClose: () => setTimeout(combobox.resetSelectedOption, 0),
  });
  return (
    <Combobox
      store={combobox}
      size="xs"
      position="bottom-end"
      classNames={{ dropdown: classes.dropdown }}
      onOptionSubmit={(v) => {
        combobox.closeDropdown();
        if (Number(v) !== value) onChange(Number(v));
      }}
    >
      <Combobox.Target targetType="button" withExpandedAttribute>
        <InputBase
          component="button"
          type="button"
          size="xs"
          radius="md"
          pointer
          className={classes.select}
          classNames={{ input: classes.qualityInput }}
          rightSection={<Combobox.Chevron size="xs" />}
          rightSectionPointerEvents="none"
          aria-label={`${t("quality.label")}: ${qualityText(rows[value])}`}
          onClick={() => combobox.toggleDropdown()}
        >
          <QualityLabel row={rows[value]} />
        </InputBase>
      </Combobox.Target>
      <Combobox.Dropdown data-composed>
        <Combobox.Options aria-label={t("quality.label")}>
          <ScrollArea.Autosize {...LIST_SCROLL}>
            {rows.map((row, i) => (
              <Combobox.Option
                key={i}
                value={String(i)}
                active={i === value}
                aria-selected={i === value}
                data-checked={i === value || undefined}
                data-reverse
                className={Combobox.classes.optionsDropdownOption}
              >
                <QualityLabel row={row} />
                {i === value && <CheckIcon className={Combobox.classes.optionsDropdownCheckIcon} />}
              </Combobox.Option>
            ))}
          </ScrollArea.Autosize>
        </Combobox.Options>
      </Combobox.Dropdown>
    </Combobox>
  );
}

/** Языки звука: «Английский (оригинал)», «Немецкий»…; список не нужен — пусто (audioLanguages). */
function useLanguageOptions(rows: AudioRow[]): { value: string; label: string }[] {
  const { t, lang } = useI18n();
  return useMemo(() => {
    const langs = audioLanguages(rows);
    const codes = langs.map((l) => l.code);
    return langs.map(({ code, original }) => {
      const name =
        code === UNDETERMINED ? t("audio.languageUnknown") : languageName(shortLanguageCode(code, codes), lang);
      return { value: code, label: original ? `${name} (${t("audio.original")})` : name };
    });
  }, [rows, lang, t]);
}

export function LanguageSelect({
  rows,
  value,
  onChange,
}: {
  rows: AudioRow[];
  value: string;
  onChange: (code: string) => void;
}) {
  const { t } = useI18n();
  const options = useLanguageOptions(rows);
  return (
    <Select
      className={classes.select}
      data={options}
      value={value}
      searchable={options.length > 8}
      comboboxProps={{ position: "bottom-end", classNames: { dropdown: classes.dropdown } }}
      maxDropdownHeight={DROPDOWN_HEIGHT}
      aria-label={t("group.audio")}
      onChange={(code) => code && onChange(code)}
    />
  );
}

/**
 * Невидимый раскрытый список для замера: тот же Combobox, те же строки, у каждой — галочка
 * выбранной. Шириной по содержимому, а не по полю, — это и меряется. hideDetached выключен:
 * иначе Popover прячет список (display: none), раз его цель не видна.
 */
function GhostList({ listRef, children }: { listRef: Ref<HTMLDivElement>; children: ReactNode }) {
  const store = useCombobox({ opened: true });
  return (
    <Combobox
      store={store}
      size="xs"
      withinPortal={false}
      hideDetached={false}
      width="max-content"
      transitionProps={{ duration: 0 }}
    >
      <Combobox.Target>
        <span />
      </Combobox.Target>
      <Combobox.Dropdown ref={listRef} data-composed>
        <Combobox.Options>
          <ScrollArea.Autosize {...LIST_SCROLL}>{children}</ScrollArea.Autosize>
        </Combobox.Options>
      </Combobox.Dropdown>
    </Combobox>
  );
}

/**
 * Ширина обоих списков — по самой длинной строке обоих списков этого видео. Мерят невидимые
 * двойники из тех же компонентов Mantine: поле, где все строки лежат стопкой в одной ячейке
 * сетки, и раскрытый список. Берётся большее: раскрытый список встаёт ровно под поле. Считаются
 * оба, даже если группа выключена: ширина не прыгает. Уходит переменной --fs-header-select-w;
 * в узкой строке заголовка поле сжимается.
 */
export function HeaderSelectWidth({ form, children }: { form: Form; children: ReactNode }) {
  const field = useRef<HTMLDivElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState<number | null>(null);
  const rows = form.ladder.video;
  const langs = useLanguageOptions(form.ladder.audio);
  const labels = [
    ...rows.map((row, i) => ({ value: `q${i}`, text: qualityText(row), node: <QualityLabel row={row} /> })),
    ...langs.map(({ value, label }) => ({ value, text: label, node: <span>{label}</span> })),
  ];
  // Ширина раскладки, а не getBoundingClientRect: тот учитывает transform предков (форма
  // въезжает анимацией), и поле выходило на пиксель шире. Перемер — и когда ширину меняет
  // догруженный шрифт
  useResizeObserver(
    [field, list],
    () => {
      const els = [field.current, list.current].filter((e) => e !== null);
      setWidth(Math.ceil(Math.max(...els.map((e) => parseFloat(getComputedStyle(e).width)))));
    },
    [labels.map((l) => l.text).join("|")],
  );
  const style = width ? ({ "--fs-header-select-w": `${width}px` } as CSSProperties) : undefined;
  return (
    <div className={classes.width} style={style}>
      <div className={classes.ghost} aria-hidden>
        <div ref={field} className={classes.ghostField}>
          <InputBase
            component="div"
            size="xs"
            radius="md"
            classNames={{ input: classes.qualityInput }}
            rightSection={<Combobox.Chevron size="xs" />}
          >
            <span className={classes.stack}>
              {labels.map((l) => (
                <Fragment key={l.value}>{l.node}</Fragment>
              ))}
            </span>
          </InputBase>
        </div>
        <GhostList listRef={list}>
          {labels.map((l) => (
            <Combobox.Option
              key={l.value}
              value={l.value}
              data-checked
              data-reverse
              className={Combobox.classes.optionsDropdownOption}
            >
              {l.node}
              <CheckIcon className={Combobox.classes.optionsDropdownCheckIcon} />
            </Combobox.Option>
          ))}
        </GhostList>
      </div>
      {children}
    </div>
  );
}
