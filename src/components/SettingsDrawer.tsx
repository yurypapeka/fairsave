// Настройки — лист на всё окно со стрелкой «назад». Внутри — второй лист «О программе и
// лицензии»: та же стрелка ведёт назад к настройкам, а не закрывает их.
import { ActionIcon, Drawer, Loader, Radio, SegmentedControl, Stack, Tooltip, UnstyledButton } from "@mantine/core";
import { IconArrowUpRight, IconChevronLeft, IconChevronRight, IconInfoCircle, IconRefresh } from "@tabler/icons-react";
import { useCallback, useEffect, useRef, useState } from "react";
import type { EngineStatus } from "../lib/contract";
import { type CheckOutcome, engineBusy } from "../lib/engine";
import { usePlatform } from "../lib/platform";
import { reportProblem } from "../lib/report";
import { useRunning } from "../lib/running";
import { type DefaultChoice, updateSettings, useSettings } from "../lib/settings";
import { type Lang, type MessageKey, useI18n } from "../i18n";
import { AboutPage } from "./AboutPage";
import { AppUpdateLine } from "./AppUpdateLine";
import { SwitchRow } from "./SwitchRow";
import classes from "./SettingsDrawer.module.css";

/** Куда открыть лист: строка движка ведёт к «Проверить обновления», пункт меню — туда же и сразу проверяет */
export type SettingsSection = "updates" | "check" | "about" | null;

/** Сколько висит итог проверки — «Актуальная версия», «Обновлено» — потом строка пустеет */
const RESULT_SHOWN_MS = 10_000;

const OUTCOME_TEXT: Record<CheckOutcome, MessageKey> = {
  updated: "footer.updated",
  up_to_date: "footer.upToDate",
  failed: "settings.check.failed",
};

/**
 * Черта под заголовком листа — есть ли под ним содержимое. После программной прокрутки
 * ставится сразу: событие scroll браузер шлёт только со следующим кадром.
 */
function markScrolled(box: HTMLElement): void {
  box.toggleAttribute("data-scrolled", box.scrollTop > 0);
}

/**
 * ⓘ через пробел после подписи, пояснение — в подсказке (тот же значок, что у строк
 * VIDEO и AUDIO). Значок живёт внутри <label>, поэтому щелчок по нему гасится: он
 * открывает пояснение, а не переключает то, что подписано.
 */
function InfoTip({ text }: { text: string }) {
  return (
    <>
      {" "}
      <Tooltip label={text} openDelay={120}>
        <span className={classes.info} role="img" aria-label={text} onClick={(e) => e.preventDefault()}>
          <IconInfoCircle size={14} stroke={1.6} />
        </span>
      </Tooltip>
    </>
  );
}

export function SettingsDrawer({
  opened,
  section,
  request = 0,
  onClose,
  engine,
  jobRunning,
  onCheckUpdates,
  initialLicense,
}: {
  opened: boolean;
  section: SettingsSection;
  /** Новый номер — снова на страницу section, даже если лист уже открыт */
  request?: number;
  onClose: () => void;
  engine: EngineStatus | null;
  /** Идёт скачивание: перезапуск его оборвал бы */
  jobRunning: boolean;
  /** «Проверить обновления» — actions.checkUpdates */
  onCheckUpdates: () => Promise<CheckOutcome | null>;
  /** Раскрытая лицензия на листе «О программе» */
  initialLicense?: string | null;
}) {
  const { t } = useI18n();
  const { ownTitleBar } = usePlatform();
  const settings = useSettings();
  const [checking, runCheck] = useRunning();
  const [outcome, setOutcome] = useState<CheckOutcome | null>(null);
  const [page, setPage] = useState<"main" | "about">(section === "about" ? "about" : "main");
  const updatesRef = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!outcome) return;
    const id = setTimeout(() => setOutcome(null), RESULT_SHOWN_MS);
    return () => clearTimeout(id);
  }, [outcome]);

  const checkAll = useCallback(
    () =>
      runCheck(async () => {
        setOutcome(null);
        setOutcome(await onCheckUpdates());
      }),
    [runCheck, onCheckUpdates],
  );

  // Открыли или позвали снова — на страницу, куда звали
  useEffect(() => {
    if (!opened) return;
    setPage(section === "about" ? "about" : "main");
    if (section !== "updates" && section !== "check") return;
    if (section === "check") void checkAll();
    // Лист выезжает ~200 мс; прокручиваем сам лист, а не документ (scrollIntoView
    // двигал бы и окно под ним)
    const id = setTimeout(() => {
      const el = updatesRef.current;
      const box = el?.closest(`.${classes.content}`) as HTMLElement | null;
      if (!el || !box) return;
      const header = box.querySelector(`.${classes.header}`) as HTMLElement | null;
      const top = el.getBoundingClientRect().top - box.getBoundingClientRect().top + box.scrollTop;
      box.scrollTo({ top: Math.max(0, top - (header?.offsetHeight ?? 0) - 8) });
      markScrolled(box);
    }, 260);
    return () => clearTimeout(id);
  }, [opened, section, request, checkAll]);

  // Черта под заголовком листа, когда под него уехало содержимое. Содержимое рисуется в
  // портале на следующем кадре после открытия, поэтому слушатель вешает ref-колбэк, а не эффект на opened
  const detachScroll = useRef<(() => void) | null>(null);
  const bodyRef = useCallback((el: HTMLDivElement | null) => {
    detachScroll.current?.();
    detachScroll.current = null;
    const box = el?.closest(`.${classes.content}`) as HTMLElement | null;
    if (!box) return;
    const mark = () => markScrolled(box);
    mark();
    box.addEventListener("scroll", mark, { passive: true });
    detachScroll.current = () => box.removeEventListener("scroll", mark);
  }, []);

  const presets: { value: DefaultChoice; label: string }[] = [
    { value: "max_quality", label: t("preset.max") },
    { value: "last", label: t("preset.last") },
    { value: "compact", label: t("preset.small") },
  ];

  // Движок сам что-то обновляет или ставит (старт, раз в 6 ч, по заданию): строка
  // крутится и не нажимается — ход виден в строке движка
  const working = checking || (!!engine && engineBusy(engine));

  const onBack = () => (page === "about" ? setPage("main") : onClose());

  return (
    <Drawer
      opened={opened}
      onClose={onClose}
      size="100%"
      padding="lg"
      withCloseButton={false}
      withOverlay={false}
      classNames={{ header: classes.header, body: classes.body, content: classes.content }}
      title={
        <span className={classes.titleRow}>
          <ActionIcon size={28} onClick={onBack} aria-label={t("settings.back")} className={classes.back}>
            <IconChevronLeft size={18} stroke={1.8} />
          </ActionIcon>
          {/* Фокус при открытии — на заголовок: нет кольца фокуса на «назад», чтец экрана начинает с названия */}
          <span className={classes.title} tabIndex={-1} data-autofocus>
            {t(page === "about" ? "settings.about" : "settings.title")}
          </span>
        </span>
      }
    >
      {ownTitleBar && <div className={classes.dragStrip} data-tauri-drag-region="deep" aria-hidden />}
      <div ref={bodyRef}>
        {page === "about" ? (
          <AboutPage engine={engine} initialLicense={initialLicense ?? null} />
        ) : (
          <Stack gap={28}>
            <section className={classes.section}>
              <h3 className={classes.heading}>{t("settings.preset")}</h3>
              <Radio.Group value={settings.preset} onChange={(v) => updateSettings({ preset: v as DefaultChoice })}>
                <Stack gap={10}>
                  {presets.map((p) => (
                    <Radio key={p.value} value={p.value} label={p.label} classNames={{ label: classes.optLabel }} />
                  ))}
                </Stack>
              </Radio.Group>
            </section>

            <section className={classes.section}>
              <SwitchRow
                label={
                  <>
                    {t("settings.mkv")}
                    <InfoTip text={t("settings.mkv.hint")} />
                  </>
                }
                checked={settings.editorReady}
                onChange={(on) => updateSettings({ editorReady: on })}
              />
            </section>

            <section className={classes.section}>
              {/* Запрос к SponsorBlock идёт при чтении каждой ссылки YouTube — человек решает
                  сам. Выключен — режим ни на что не влияет и не показан */}
              <SwitchRow
                label={
                  <>
                    {t("settings.sponsor.lookup")}
                    <InfoTip text={t("settings.sponsor.lookup.hint")} />
                  </>
                }
                checked={settings.sponsorLookup}
                onChange={(on) => updateSettings({ sponsorLookup: on })}
              />
              {settings.sponsorLookup && (
                <SegmentedControl
                  fullWidth
                  value={settings.sponsorMode}
                  onChange={(v) => updateSettings({ sponsorMode: v as "mark" | "remove" })}
                  data={[
                    { value: "mark", label: t("settings.sponsor.mark") },
                    {
                      value: "remove",
                      label: (
                        <span>
                          {t("settings.sponsor.remove")}
                          <InfoTip text={t("settings.sponsor.remove.hint")} />
                        </span>
                      ),
                    },
                  ]}
                />
              )}
            </section>

            <section className={classes.section}>
              <h3 className={classes.heading}>{t("settings.language")}</h3>
              <SegmentedControl
                fullWidth
                value={settings.language}
                onChange={(v) => updateSettings({ language: v as Lang })}
                data={[
                  { value: "en", label: "English" },
                  { value: "ru", label: "Русский" },
                ]}
              />
            </section>

            {engine && engine.app_update.phase !== "off" && (
              <section className={classes.section}>
                <SwitchRow
                  label={
                    <>
                      {t("update.auto")}
                      <InfoTip text={t("update.auto.hint")} />
                    </>
                  }
                  checked={settings.autoUpdate}
                  onChange={(on) => updateSettings({ autoUpdate: on })}
                />
                <AppUpdateLine update={engine.app_update} jobRunning={jobRunning} />
              </section>
            )}

            <div className={classes.navGroup}>
              <UnstyledButton
                ref={updatesRef}
                className={classes.navRow}
                disabled={!engine || working}
                onClick={() => void checkAll()}
              >
                <span>{t("settings.checkUpdates")}</span>
                <span className={classes.navValue} data-warning={outcome === "failed" || undefined} role="status">
                  {working ? (
                    <Loader size={12} color="var(--fs-dim)" />
                  ) : outcome ? (
                    t(OUTCOME_TEXT[outcome])
                  ) : (
                    <IconRefresh size={15} stroke={1.8} className={classes.navChevron} />
                  )}
                </span>
              </UnstyledButton>
              <UnstyledButton className={classes.navRow} onClick={() => setPage("about")}>
                <span>{t("settings.about")}</span>
                <IconChevronRight size={16} stroke={1.8} className={classes.navChevron} />
              </UnstyledButton>
              <UnstyledButton className={classes.navRow} onClick={() => void reportProblem(engine)}>
                <span>{t("report.problem")}</span>
                <IconArrowUpRight size={16} stroke={1.8} className={classes.navChevron} />
              </UnstyledButton>
            </div>
          </Stack>
        )}
      </div>
    </Drawer>
  );
}
