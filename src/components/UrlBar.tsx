import { CloseButton, Loader, TextInput, Tooltip, UnstyledButton, VisuallyHidden } from "@mantine/core";
import { useEffect, useRef, useState } from "react";
import { usePlatform } from "../lib/platform";
import { displayUrl, normalizeUrl } from "../lib/url";
import { type MessageKey, useI18n } from "../i18n";
import { SitesTip } from "./SitesTip";
import { ToolbarPair } from "./ToolbarButtons";
import classes from "./UrlBar.module.css";

interface UrlBarProps {
  /** Ссылка текущего экрана (после нормализации) */
  url: string;
  /** Поле посередине окна без фразы отказа под ним — с тенью */
  alone?: boolean;
  busy: boolean;
  disabled: boolean;
  /** Во время загрузки поле только для чтения */
  readOnly: boolean;
  dragOver: boolean;
  notice: MessageKey | null;
  autoFocus: boolean;
  onSubmit: (text: string) => void;
  onClear: () => void;
  /** ⌘V в поле — то же, что ⌘V в нём: текст буфера ложится в поле и читается */
  onPasteButton: () => void;
  /** Шестерёнка настроек рядом с полем — только на Windows: на macOS она в полосе заголовка */
  onSettings: (() => void) | null;
  /**
   * Отказ чтения ссылки: поле обведено цветом отказа (состояние error у TextInput
   * Mantine), сама фраза — под полем (ProblemView). Серый отказ — без обводки
   */
  error?: "danger" | "warning" | null;
}

/** Поправленную в поле ссылку окно читает само, когда печатать перестали; вставка и Enter читают сразу. */
const EDIT_SETTLE_MS = 1000;

export function UrlBar(p: UrlBarProps) {
  const { t } = useI18n();
  const { pasteKey } = usePlatform();
  const [text, setText] = useState(p.url);
  const [focused, setFocused] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  // Таймер «перестали печатать». Свойства — на момент срабатывания, а не правки:
  // за секунду могла начаться загрузка
  const latest = useRef(p);
  useEffect(() => {
    latest.current = p;
  });
  const settle = useRef<ReturnType<typeof setTimeout> | null>(null);
  const stopSettle = () => {
    if (settle.current !== null) clearTimeout(settle.current);
    settle.current = null;
  };
  useEffect(() => stopSettle, []);
  // Ссылка сменилась не правкой (перетащили другую, ⌘V мимо поля) — недопечатанное
  // уже не читаем: иначе через секунду оно перебило бы новую ссылку
  useEffect(() => {
    stopSettle();
    setText(p.url);
  }, [p.url]);
  /** Только правка руками: текст, который поставило само окно, не читается заново */
  const edited = (value: string) => {
    stopSettle();
    settle.current = setTimeout(() => {
      settle.current = null;
      const cur = latest.current;
      if (cur.readOnly || cur.disabled) return;
      // Ещё не ссылка (слово, адрес без точки) — молчим: «Это не ссылка» не выскакивает
      // посреди набора, его даёт только Enter. Та же ссылка, что на экране, — не заново
      const next = normalizeUrl(value);
      if (next && next !== cur.url) cur.onSubmit(value);
    }, EDIT_SETTLE_MS);
  };
  // Не в фокусе — короткий адрес с многоточием в конце (displayUrl); в фокусе — полный:
  // его правят и копируют. То, что человек набрал сам, показываем как есть
  const short = !focused && !!p.url && text === p.url;
  const shown = short ? displayUrl(p.url) : text;
  // Подсказка гаснет плавно — с последним текстом, а не пустой
  const [lastNotice, setLastNotice] = useState("");
  const noticeText = p.notice ? t(p.notice) : lastNotice;
  useEffect(() => {
    if (p.notice) setLastNotice(t(p.notice));
  }, [p.notice, t]);
  useEffect(() => {
    if (p.autoFocus && !p.disabled) input.current?.focus();
  }, [p.autoFocus, p.disabled]);

  const clear = (
    <CloseButton
      size="sm"
      aria-label={t("url.clear")}
      onClick={() => {
        stopSettle();
        setText("");
        p.onClear();
        input.current?.focus();
      }}
    />
  );
  let right: React.ReactNode = null;
  let rightWidth = 36;
  if (p.busy) {
    // Чтение идёт до 90 с — крестик остаётся: очистить поле и есть отмена пробы
    // (store.ts гасит её, как только экран ушёл с чтения)
    rightWidth = 56;
    right = (
      <span className={classes.busy}>
        <Loader size={14} color="var(--fs-dim)" />
        {clear}
      </span>
    );
  } else if (text && !p.readOnly && !p.disabled) {
    right = clear;
  } else if (!text && !p.disabled) {
    // ⌘V — часть самого поля во всю его высоту, отделённая чертой слева
    rightWidth = pasteKey.length > 2 ? 68 : 52;
    right = (
      <Tooltip label={t("url.paste")}>
        <UnstyledButton
          className={classes.paste}
          onClick={() => {
            // Как ⌘V в самом поле: не-ссылка — красная «Это не ссылка», а не заметка «в буфере нет ссылки»
            input.current?.focus();
            p.onPasteButton();
          }}
          aria-label={t("url.paste")}
        >
          {pasteKey}
        </UnstyledButton>
      </Tooltip>
    );
  }

  return (
    <div className={classes.wrap}>
      {/* Заметка о тексте мимо поля («В буфере обмена нет ссылки») — подсказка Mantine
          (Tooltip, opened) в цветах темы, как все подсказки окна */}
      <Tooltip label={noticeText} opened={!!p.notice} position="bottom-start" offset={6}>
        <div className={classes.bar}>
          <TextInput
            ref={input}
            className={classes.input}
            classNames={{ input: classes.field, wrapper: classes.wrapper }}
            value={shown}
            data-short={short || undefined}
            placeholder={t("url.placeholder")}
            aria-label={t("url.placeholder")}
            leftSection={<SitesTip disabled={!!p.notice} onPress={() => input.current?.focus()} />}
            leftSectionPointerEvents="all"
            rightSection={right}
            rightSectionWidth={rightWidth}
            rightSectionPointerEvents="all"
            disabled={p.disabled}
            readOnly={p.readOnly}
            data-drag={p.dragOver || undefined}
            data-alone={p.alone || undefined}
            error={!!p.error}
            data-tone={p.error ?? undefined}
            spellCheck={false}
            autoCorrect="off"
            autoCapitalize="off"
            autoComplete="off"
            onChange={(e) => {
              setText(e.currentTarget.value);
              edited(e.currentTarget.value);
            }}
            onMouseDown={(e) => {
              // Щелчок по короткому адресу: полный адрес целиком выделен, как в адресной
              // строке браузера, — каретка не попадает в случайное место сдвинутого текста
              if (!short || p.disabled) return;
              e.preventDefault();
              input.current?.focus();
            }}
            onFocus={(e) => {
              const wasShort = short;
              setFocused(true);
              if (wasShort) {
                const el = e.currentTarget;
                requestAnimationFrame(() => el.select());
              }
            }}
            onBlur={() => setFocused(false)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                stopSettle();
                p.onSubmit(e.currentTarget.value);
              }
              if (e.key === "Escape" && !p.readOnly) {
                stopSettle();
                setText("");
                p.onClear();
              }
            }}
            onPaste={(e) => {
              const pasted = e.clipboardData.getData("text");
              if (!pasted) return;
              // Вставка — это и есть действие: читаем ссылку сразу, без Enter
              e.preventDefault();
              stopSettle();
              if (!p.readOnly) setText(pasted.trim());
              p.onSubmit(pasted);
            }}
          />
          {p.onSettings && <ToolbarPair onSettings={p.onSettings} />}
        </div>
      </Tooltip>
      {p.notice && <VisuallyHidden role="status">{t(p.notice)}</VisuallyHidden>}
    </div>
  );
}
