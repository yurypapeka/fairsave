// Окно — отображение машины состояний: у каждого экрана один вид. Сверху вниз: ссылка · шапка ·
// триммер · VIDEO · AUDIO · опции · (липкий низ) «Скачать» с папкой.
import { useHotkeys } from "@mantine/hooks";
import { type CSSProperties, type ReactNode, useCallback, useEffect, useRef, useState } from "react";
import { api } from "./lib/api";
import { useCountdown } from "./lib/clock";
import { assertNever } from "./lib/exhaustive";
import { usePlatform } from "./lib/platform";
import { toneFor } from "./lib/problem";
import { useScrollEdges } from "./lib/resize";
import { useRunning } from "./lib/running";
import { useWindowInput } from "./lib/windowInput";
import { type Form, tracksOf } from "./state/form";
import { sizeOf } from "./state/request";
import { isBestAvailable } from "./state/selection";
import { footerHidden, footerMute, layoutOf } from "./state/selectors";
import type { Store } from "./state/store";
import { isTrimmable } from "./state/trim";
import { useFairSave } from "./state/useFairSave";
import { CancelBar, DoneBar, DownloadBar, useSizeLabel } from "./components/BottomBar";
import { DoneView } from "./components/DoneView";
import { FooterSlot, useEngineLine } from "./components/EngineLine";
import { HeaderSelectWidth } from "./components/HeaderSelect";
import { MediaHeader } from "./components/MediaHeader";
import { Options } from "./components/Options";
import { ProbingView } from "./components/ProbingView";
import { ProblemView } from "./components/ProblemView";
import { ProgressView } from "./components/ProgressView";
import { type SettingsSection, SettingsDrawer } from "./components/SettingsDrawer";
import { SetupBar, SetupProblem } from "./components/SetupView";
import { TitleBar } from "./components/TitleBar";
import { ToolbarPair } from "./components/ToolbarButtons";
import { AudioGroup, BestAvailable, VideoGroup } from "./components/TrackGroups";
import { Trimmer } from "./components/Trimmer";
import { UrlBar } from "./components/UrlBar";
import classes from "./App.module.css";

/** Мок: лист настроек, открытый сразу */
export interface InitialSheet {
  section: SettingsSection;
  /** Раскрытая лицензия на листе «О программе» */
  license: string | null;
}

export default function App({
  store,
  sheet = null,
  mock,
}: {
  store: Store;
  sheet?: InitialSheet | null;
  /** Браузерный мок: рисуем «светофоры», которых в Tauri нарисует сама macOS */
  mock: boolean;
}) {
  const platform = usePlatform();
  const { actions, frozen } = store;
  const { state, notice, outDir, home, fileName } = useFairSave(store);
  const [settingsOpen, setSettingsOpen] = useState(sheet !== null);
  const [settingsSection, setSettingsSection] = useState<SettingsSection>(sheet?.section ?? null);
  const [settingsRequest, setSettingsRequest] = useState(0);
  const [retryingSetup, runSetupRetry] = useRunning();
  const sizeLabel = useSizeLabel();
  const { screen: s, engine } = state;
  const layout = layoutOf(state);
  // Строка движка молчит, пока ход показывает сам экран: настройка и починка (footerHidden)
  const engineLine = useEngineLine({ engine, frozen, mute: footerMute(state) });
  const lineShown = layout.setup || footerHidden(state) ? null : engineLine;
  const openSettings = useCallback((section: SettingsSection = null) => {
    setSettingsSection(section);
    setSettingsRequest((n) => n + 1);
    setSettingsOpen(true);
  }, []);
  // Щелчок по строке движка: отказ — проверить ещё раз здесь же (ход виден в строке),
  // остальное — настройки у «Проверить обновления»
  const [, recheck] = useRunning();
  const onEngineLine = () => {
    if (!lineShown?.warning) return openSettings("updates");
    void recheck(actions.checkUpdates);
  };
  // Отказ скачивания с ожиданием (retry_after): «Скачать» выключена, пока идёт отсчёт
  const waitLeft = useCountdown(s.name === "download_failed" ? s.retryAt : null);

  const dragOver = useWindowInput(actions);
  // Для Windows: меню с «Настройками…» есть только на macOS
  useHotkeys([["mod+comma", () => openSettings()]]);
  useEffect(() => {
    const listening = api().onMenu((target) => openSettings(target === "settings" ? null : target));
    return () => void listening.then((unlisten) => unlisten());
  }, [openSettings]);

  // Черта над нижней панелью — когда ниже есть содержимое; под верхней — когда что-то уехало под поле
  const scrollRef = useRef<HTMLElement>(null);
  const { moreAbove, moreBelow, scrollbar, measure } = useScrollEdges(scrollRef);

  /** Форма — в ready и после отказа скачивания */
  const formView = (form: Form, problem: ReactNode) => {
    const { media, ladder } = form;
    const best = isBestAvailable(ladder);
    return (
      // Прямая ссылка: форма во всю высоту, «Лучшее доступное» — посередине (data-fill)
      <div className={classes.form} data-fill={best || undefined}>
        <MediaHeader media={media} />
        {problem}
        {isTrimmable(media) && (
          <Trimmer
            duration={media.duration!}
            trim={form.trim}
            heatmap={media.heatmap}
            chapters={media.chapters}
            sponsors={media.sponsor_segments}
            onChange={(range) => actions.dispatch({ type: "set_trim", range })}
          />
        )}
        {best ? (
          <BestAvailable sourceCount={ladder.source_count} />
        ) : (
          <HeaderSelectWidth form={form}>
            {ladder.video.length > 0 && <VideoGroup form={form} actions={actions} />}
            {ladder.audio.length > 0 && !tracksOf(form).video?.combined && <AudioGroup form={form} actions={actions} />}
          </HeaderSelectWidth>
        )}
        <Options form={form} actions={actions} />
      </div>
    );
  };

  const downloadBar = (form: Form, opts: { cancelledNote?: boolean; locked?: boolean; waiting?: boolean }) => {
    const size = sizeOf(form);
    return (
      <DownloadBar
        size={size && sizeLabel(size.bytes, size.approx)}
        target={{ outDir, home, fileName, locked: opts.locked, onPick: () => void actions.pickFolder() }}
        waiting={opts.waiting}
        cancelledNote={opts.cancelledNote}
        onDownload={actions.download}
      />
    );
  };

  /** Содержимое экрана и низ окна */
  const view = (): { content: ReactNode; bottom?: ReactNode } => {
    if (layout.setup && engine) {
      const retry = () => void runSetupRetry(actions.retrySetup);
      return { content: <SetupProblem engine={engine} retrying={retryingSetup} onRetry={retry} /> };
    }
    switch (s.name) {
      case "idle":
        return { content: null };
      case "probing":
        return { content: <ProbingView screen={s} engine={engine} /> };
      case "probe_failed":
        return { content: <ProblemView screen={s} engine={engine} actions={actions} /> };
      case "ready":
        return { content: formView(s.form, null), bottom: downloadBar(s.form, { cancelledNote: s.cancelled }) };
      case "downloading":
        return {
          content: (
            <div className={classes.form}>
              <MediaHeader media={s.form.media} />
              <ProgressView form={s.form} job={s.job} fileName={fileName} engine={engine} />
            </div>
          ),
          bottom: <CancelBar cancelling={s.job.cancelling} onCancel={actions.cancel} />,
        };
      case "download_failed":
        return {
          content: formView(s.form, <ProblemView screen={s} engine={engine} actions={actions} />),
          // «Скачать» выключена без причины, пока идёт отсчёт или действие отказа: что идёт — в карточке
          bottom: downloadBar(s.form, { locked: s.pending, waiting: waitLeft > 0 || s.pending }),
        };
      case "done":
        return {
          content: (
            <div className={classes.form}>
              <MediaHeader media={s.form.media} />
              <DoneView result={s.result} home={home} />
            </div>
          ),
          bottom: <DoneBar onNew={actions.clear} />,
        };
      default:
        return assertNever(s);
    }
  };
  const { content, bottom } = view();

  // Отказ чтения обводит поле своим цветом; серый (плейлист, нужен вход) — без обводки
  const fieldTone = layout.fieldProblem ? toneFor(layout.fieldProblem) : null;

  return (
    <div
      className={classes.app}
      // Поле (полоса) посередине окна, отказ под ним; пришла форма — поле уезжает наверх (.lift)
      data-centered={layout.centered || undefined}
      data-failed={layout.failed || undefined}
    >
      {platform.ownTitleBar && (
        <TitleBar fakeLights={mock} status={lineShown} onSettings={() => openSettings()} onStatus={onEngineLine} />
      )}
      <div className={classes.lift} aria-hidden />
      <div
        className={classes.top}
        data-titlebar={platform.ownTitleBar || undefined}
        data-shadow={moreAbove || undefined}
      >
        {layout.setup && engine ? (
          <SetupBar engine={engine} totals={state.setupTotals} />
        ) : (
          <UrlBar
            url={"url" in s ? s.url : ""}
            alone={layout.alone}
            busy={s.name === "probing"}
            disabled={!engine}
            readOnly={s.name === "downloading"}
            dragOver={dragOver}
            notice={notice}
            autoFocus={s.name === "idle" && !frozen}
            onSubmit={actions.submit}
            onClear={actions.clear}
            onPasteButton={() => void actions.pasteIntoField()}
            // macOS: шестерёнка — в полосе заголовка, поле во всю ширину
            onSettings={platform.ownTitleBar ? null : () => openSettings()}
            error={fieldTone === "dim" ? null : fieldTone}
          />
        )}
      </div>
      {/* Windows, настройка: поля нет — кофе и шестерёнка в правом верхнем углу, где они стоят у поля */}
      {layout.setup && !platform.ownTitleBar && (
        <div className={classes.cornerSettings}>
          <ToolbarPair onSettings={() => openSettings()} />
        </div>
      )}
      <main
        ref={scrollRef}
        className={classes.content}
        onScroll={measure}
        data-screen={layout.setup ? "setup" : s.name}
        style={{ "--fs-scrollbar": `${scrollbar}px` } as CSSProperties}
      >
        {content}
      </main>
      <div className={classes.bottom} data-shadow={moreBelow || undefined}>
        {bottom}
        {/* Windows и Linux: строка движка внизу, её место держится всегда (на macOS — в заголовке) */}
        {!platform.ownTitleBar && <FooterSlot info={lineShown} onClick={onEngineLine} />}
      </div>
      <SettingsDrawer
        opened={settingsOpen}
        section={settingsSection}
        request={settingsRequest}
        onClose={() => setSettingsOpen(false)}
        engine={engine}
        jobRunning={s.name === "downloading"}
        onCheckUpdates={actions.checkUpdates}
        initialLicense={sheet?.license ?? null}
      />
    </div>
  );
}
