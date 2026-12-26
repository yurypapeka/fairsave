// Все визуальные токены окна. Компоненты берут их CSS-переменными --fs-*.
import {
  ActionIcon,
  Badge,
  Button,
  Checkbox,
  type CSSVariablesResolver,
  createTheme,
  Drawer,
  Kbd,
  type MantineColorsTuple,
  Radio,
  RangeSlider,
  rem,
  SegmentedControl,
  Select,
  Switch,
  TextInput,
  Tooltip,
} from "@mantine/core";

type Palette = {
  bg: string;
  surface: string;
  /** Наведение на строку списка */
  hover: string;
  border: string;
  text: string;
  /** Вторичный ТЕКСТ: ≥ 4.5:1 на bg и surface (#6E6E73 — 5.07:1, тёмная #98989D — 5.93:1) */
  dim: string;
  /** Только значки, рамки, выключенное — НЕ текст: 2.21:1 и 2.84:1, ниже WCAG AA 4.5:1 */
  faint: string;
  /** Ссылки, радио, полоса прогресса */
  accent: string;
  /** Заливка главной кнопки под белым текстом: в тёмной теме #8A7BFF с белым — 3.30:1 (ниже AA),
   *  поэтому кнопка темнее акцента — #7558F9, 4.65:1 */
  button: string;
  buttonHover: string;
  /** Выбранная строка: accent 8 % / 16 % */
  accentSoft: string;
  /** Выделенный текст: accent 30 % / 45 %, как системное выделение macOS (accentSoft на сером не виден) */
  selection: string;
  /** Текст на акцентной кнопке */
  onAccent: string;
  /** Черта на акцентной кнопке — между «Скачать» и папкой */
  onAccentDivider: string;
  success: string;
  danger: string;
  warning: string;
  /** Ручки триммера, пока выбран весь ролик: нейтральные, не акцент */
  handle: string;
  /** «Часто пересматривают» вне выбранного отрезка */
  heat: string;
  /** …и внутри него */
  heatSelected: string;
  /** Спонсорские вставки на дорожке триммера */
  sponsor: string;
  /** Рамка невыбранной радиокнопки и флажка — 3.26:1: серый Mantine (1.49:1) ниже 3:1, нужных
   *  элементу управления */
  control: string;
  /** Подсказки — в цветах темы, как в macOS (Mantine по умолчанию инвертирует) */
  tooltipBg: string;
  tooltipBorder: string;
  tooltipShadow: string;
};

const palette: { light: Palette; dark: Palette } = {
  light: {
    bg: "#FFFFFF",
    surface: "#F5F5F7",
    hover: "rgba(29, 29, 31, 0.04)",
    border: "#E5E5EA",
    text: "#1D1D1F",
    dim: "#6E6E73",
    faint: "#AEAEB2",
    accent: "#6232E8",
    button: "#6232E8",
    buttonHover: "#4E28BB",
    accentSoft: "rgba(98, 50, 232, 0.08)",
    selection: "rgba(98, 50, 232, 0.3)",
    onAccent: "#FFFFFF",
    onAccentDivider: "rgba(255, 255, 255, 0.28)",
    success: "#1F9D55",
    danger: "#D93025",
    // Текст 11–13 px: #A05E00 — 5.1:1 на белом и 4.7:1 на #F5F5F7 (AA)
    warning: "#A05E00",
    // #E5E5EA (border) на дорожке #F5F5F7 почти не виден — на шаг темнее
    handle: "#D1D1D6",
    heat: "rgba(29, 29, 31, 0.13)",
    heatSelected: "rgba(98, 50, 232, 0.30)",
    sponsor: "#1F9D55",
    control: "#8E8E93",
    tooltipBg: "#FFFFFF",
    tooltipBorder: "rgba(0, 0, 0, 0.12)",
    tooltipShadow: "0 4px 14px rgba(0, 0, 0, 0.12)",
  },
  dark: {
    bg: "#1C1C1E",
    surface: "#2C2C2E",
    hover: "rgba(245, 245, 247, 0.05)",
    border: "#3A3A3C",
    text: "#F5F5F7",
    dim: "#98989D",
    faint: "#636366",
    accent: "#8A7BFF",
    button: "#7558F9",
    buttonHover: "#694DE3",
    accentSoft: "rgba(138, 123, 255, 0.16)",
    selection: "rgba(138, 123, 255, 0.45)",
    onAccent: "#FFFFFF",
    onAccentDivider: "rgba(255, 255, 255, 0.28)",
    success: "#34C759",
    danger: "#FF6961",
    // #FFB340 на #1C1C1E — 9.5:1
    warning: "#FFB340",
    handle: "#48484A",
    heat: "rgba(245, 245, 247, 0.14)",
    heatSelected: "rgba(138, 123, 255, 0.42)",
    sponsor: "#34C759",
    control: "#6C6C70",
    tooltipBg: "#2C2C2E",
    tooltipBorder: "rgba(255, 255, 255, 0.12)",
    tooltipShadow: "0 4px 14px rgba(0, 0, 0, 0.5)",
  },
};

/**
 * Серые Mantine — из того же семейства, что токены выше: умолчания компонентов иначе тянут
 * холодные сине-серые. Роли индексов — как у Mantine: gray-1 = surface (подложка
 * SegmentedControl), gray-7 = dim; dark-7 = bg, dark-6 = surface (поля), dark-0 — текст.
 */
const gray: MantineColorsTuple = [
  "#FAFAFA",
  "#F5F5F7",
  "#EDEDF0",
  "#E5E5EA",
  "#D1D1D6",
  "#AEAEB2",
  "#8E8E93",
  "#6E6E73",
  "#48484A",
  "#1D1D1F",
];

const dark: MantineColorsTuple = [
  "#F5F5F7",
  "#C7C7CC",
  "#98989D",
  "#7C7C80",
  "#636366",
  "#48484A",
  "#2C2C2E",
  "#1C1C1E",
  "#161618",
  "#0E0E10",
];

/** Размеры и ритм (4-пиксельная сетка). Не зависят от темы. */
export const metrics = {
  gutter: 16,
  /** Полоса заголовка macOS 27 с titleBarStyle Overlay — 32 px (замерено) */
  titleBar: 32,
  /** «Светофоры» macOS 27 — 14 px, верх — y − 9 от trafficLightPosition.y (tao и AppKit считают от
   *  низа полосы): при y 27 — 18…32, центр на 25, вровень с кнопками справа */
  lightsTop: 18,
  lightsSize: 14,
  urlHeight: 36,
  /** Выпадающие списки (качество, язык звука, субтитры) — на 4 px ниже xs Mantine (styles.css) */
  selectHeight: 26,
  rowHeight: 32,
  buttonHeight: 40,
  /** Радиус кнопок и полей — ближе к углу окна macOS 27 (≈15 pt) */
  radius: 12,
  rowRadius: 8,
  trackHeight: 28,
  handleWidth: 10,
  /** Значки шестерёнки и «Угостить кофе»: шестерня Tabler рисуется с полями (в 19 px видно 15.5),
   *  чашка заполняет квадрат по высоте — так на глаз они одного размера */
  gearIcon: 19,
  coffeeIcon: 17,
  /** Высота заглавной в долях кегля (SF Pro 0.705, Segoe UI 0.700): по её середине стоят кольцо
   *  ожидания и крутилка у ссылки отказа */
  capHeight: 0.705,
  /** Диаметр кольца ожидания и крутилки — в кеглях строки */
  linkIndicator: 1,
  countdownStroke: 2,
};

/** Тень всплывающих списков и поля посередине окна (theme.shadows.md): тени Mantine от схемы не зависят. */
const shadowMd = "0 8px 24px rgba(0, 0, 0, 0.14), 0 1px 3px rgba(0, 0, 0, 0.08)";

/** «Светофоры» браузерного мока: в окне Tauri их рисует macOS (titleBarStyle Overlay). */
const mockChrome = { close: "#FF5F57", minimize: "#FEBC2E", zoom: "#28C840", ring: "rgba(0, 0, 0, 0.12)" };

export const fonts = {
  sans: '-apple-system, BlinkMacSystemFont, "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif',
  mono: 'ui-monospace, "SF Mono", "Cascadia Mono", Consolas, monospace',
};

type TypeScale = {
  /** Название ролика и заголовок листа настроек (600) */
  headline: number;
  /** Обычный текст: строки форматов, подписи, кнопки */
  body: number;
  /** Вторичный текст: кодек и битрейт, строки состояния, папка */
  small: number;
  /** Подписи и пояснения, строка движка */
  caption: number;
  /** Значки AI, 5.1, замок DRM */
  badge: number;
  /** Тексты лицензий: длинные, плотнее подписей */
  license: number;
};

/**
 * Кегли по системе: macOS — размеры элементов управления AppKit (13/12/11/10), Windows — шкала
 * Fluent (Body 14, Caption 12; мельче 12 у Segoe UI не бывает). В CSS — переменные --fs-fz-*;
 * набор Windows включает html[data-os="windows"] (typeScaleCss) вместе с размерами Mantine.
 */
export const typeScale: { mac: TypeScale; windows: TypeScale } = {
  mac: { headline: 15, body: 13, small: 12, caption: 11, badge: 10, license: 11.5 },
  windows: { headline: 16, body: 14, small: 12, caption: 12, badge: 11, license: 12 },
};

/** Размеры Mantine (theme.fontSizes) на обеих системах: xs — подписи, md — текст. */
const mantineSizes = {
  mac: { xs: 11, sm: 12, md: 13, lg: 15, xl: 17 },
  windows: { xs: 12, sm: 12, md: 14, lg: 16, xl: 18 },
};

function typeVars(t: TypeScale): Record<string, string> {
  return Object.fromEntries(Object.entries(t).map(([k, v]) => [`--fs-fz-${k}`, `${v}px`]));
}

/**
 * Набор Windows: html[data-os="windows"] (0,1,1) сильнее :root Mantine (0,1,0) — порядок стилей
 * не важен. data-os ставит main.tsx до первого кадра.
 */
export function typeScaleCss(): string {
  const decl = (vars: Record<string, string>) =>
    Object.entries(vars)
      .map(([k, v]) => `${k}:${v};`)
      .join("");
  const mantine = Object.fromEntries(
    Object.entries(mantineSizes.windows).map(([k, v]) => [`--mantine-font-size-${k}`, `${v}px`]),
  );
  return `html[data-os="windows"]{${decl({ ...typeVars(typeScale.windows), ...mantine })}}`;
}

// Акцент — цвет значка: #6232E8 (светлая, индекс 6) / #8A7BFF (тёмная, индекс 5)
const accent: MantineColorsTuple = [
  "#F0F0FE",
  "#E0E1FF",
  "#C3C2FF",
  "#A8A3FF",
  "#978DFF",
  "#8A7BFF",
  "#6232E8",
  "#4E28BB",
  "#3B1E90",
  "#281565",
];

function vars(p: Palette): Record<string, string> {
  return {
    "--fs-bg": p.bg,
    "--fs-surface": p.surface,
    "--fs-hover": p.hover,
    "--fs-border": p.border,
    "--fs-text": p.text,
    "--fs-dim": p.dim,
    "--fs-faint": p.faint,
    "--fs-accent": p.accent,
    "--fs-accent-soft": p.accentSoft,
    "--fs-selection": p.selection,
    "--fs-button": p.button,
    "--fs-button-hover": p.buttonHover,
    "--fs-handle": p.handle,
    "--fs-on-accent": p.onAccent,
    "--fs-on-accent-divider": p.onAccentDivider,
    "--fs-success": p.success,
    "--fs-danger": p.danger,
    "--fs-warning": p.warning,
    "--fs-heat": p.heat,
    "--fs-heat-selected": p.heatSelected,
    "--fs-sponsor": p.sponsor,
    "--fs-control": p.control,
    "--fs-tooltip-bg": p.tooltipBg,
    "--fs-tooltip-border": p.tooltipBorder,
    "--fs-tooltip-shadow": p.tooltipShadow,
    // Mantine берёт свои цвета отсюда: одна палитра на всё окно
    "--mantine-color-body": p.bg,
    "--mantine-color-text": p.text,
    "--mantine-color-dimmed": p.dim,
    // Подсказка в поле — тоже текст: dim, а не faint (контраст AA)
    "--mantine-color-placeholder": p.dim,
    "--mantine-color-default-border": p.border,
    "--mantine-color-default": p.bg,
    "--mantine-color-default-hover": p.surface,
    "--mantine-color-default-color": p.text,
    "--mantine-color-accent-light": p.accentSoft,
    "--mantine-color-accent-light-hover": p.accentSoft,
    "--mantine-color-accent-light-color": p.accent,
    "--mantine-color-error": p.danger,
    // Выключенная кнопка читается, а не тает: dim на surface — 4.65:1 / 4.85:1 (у Mantine 1.75:1);
    // так же и «Скачать», пока ждёт причину
    "--mantine-color-disabled": p.surface,
    "--mantine-color-disabled-color": p.dim,
    "--mantine-color-disabled-border": p.border,
  };
}

export const cssVariablesResolver: CSSVariablesResolver = () => ({
  variables: {
    "--fs-gutter": `${metrics.gutter}px`,
    "--fs-titlebar": `${metrics.titleBar}px`,
    "--fs-lights-top": `${metrics.lightsTop}px`,
    "--fs-lights-size": `${metrics.lightsSize}px`,
    "--fs-lights-bottom": `${metrics.lightsTop + metrics.lightsSize}px`,
    "--fs-url-h": `${metrics.urlHeight}px`,
    "--fs-select-h": `${metrics.selectHeight}px`,
    "--fs-row-h": `${metrics.rowHeight}px`,
    "--fs-button-h": `${metrics.buttonHeight}px`,
    "--fs-radius": `${metrics.radius}px`,
    "--fs-row-radius": `${metrics.rowRadius}px`,
    "--fs-track-h": `${metrics.trackHeight}px`,
    "--fs-handle-w": `${metrics.handleWidth}px`,
    "--fs-font-mono": fonts.mono,
    // Кегли macOS (и Linux) — по умолчанию; Windows переопределяет typeScaleCss
    ...typeVars(typeScale.mac),
    "--fs-mock-close": mockChrome.close,
    "--fs-mock-minimize": mockChrome.minimize,
    "--fs-mock-zoom": mockChrome.zoom,
    "--fs-mock-ring": mockChrome.ring,
  },
  light: vars(palette.light),
  dark: vars(palette.dark),
});

export const theme = createTheme({
  fontFamily: fonts.sans,
  fontFamilyMonospace: fonts.mono,
  headings: { fontFamily: fonts.sans, fontWeight: "600" },
  // 13 px — размер обычных элементов управления macOS; на Windows — шкала Fluent (typeScaleCss)
  fontSizes: Object.fromEntries(Object.entries(mantineSizes.mac).map(([k, v]) => [k, rem(v)])),
  lineHeights: { xs: "1.35", sm: "1.4", md: "1.4", lg: "1.35", xl: "1.3" },
  spacing: { xs: rem(4), sm: rem(8), md: rem(12), lg: rem(16), xl: rem(24) },
  // Скругления ближе к углу окна macOS 27
  radius: { xs: rem(5), sm: rem(8), md: rem(10), lg: rem(12), xl: rem(16) },
  defaultRadius: "md",
  primaryColor: "accent",
  primaryShade: { light: 6, dark: 5 },
  colors: { accent, gray, dark },
  // «Чёрный» Mantine — текст выбранного сегмента и наведения: тот же, что text
  black: palette.light.text,
  cursorType: "pointer",
  focusRing: "auto",
  respectReducedMotion: true,
  shadows: { md: shadowMd },
  components: {
    Button: Button.extend({
      defaultProps: { size: "sm", radius: "lg" },
      // Залитая кнопка основного цвета — своим токеном: в тёмной теме акцент для
      // белого текста слишком светлый (3.31:1), радио и прогресс остаются акцентными
      vars: (_theme, props) =>
        (props.variant ?? "filled") === "filled" && !props.color
          ? { root: { "--button-bg": "var(--fs-button)", "--button-hover": "var(--fs-button-hover)" } }
          : { root: {} },
    }),
    ActionIcon: ActionIcon.extend({ defaultProps: { variant: "subtle", color: "gray", radius: "md" } }),
    TextInput: TextInput.extend({ defaultProps: { size: "sm", radius: "lg" } }),
    Select: Select.extend({
      defaultProps: { size: "xs", radius: "md", allowDeselect: false, checkIconPosition: "right" },
    }),
    Switch: Switch.extend({ defaultProps: { size: "sm", withThumbIndicator: false } }),
    Checkbox: Checkbox.extend({ defaultProps: { size: "xs", radius: "xs" } }),
    Radio: Radio.extend({ defaultProps: { size: "xs" } }),
    SegmentedControl: SegmentedControl.extend({ defaultProps: { size: "xs", radius: "sm" } }),
    Badge: Badge.extend({ defaultProps: { size: "xs", radius: "xs", variant: "light" } }),
    Kbd: Kbd.extend({ defaultProps: { size: "xs" } }),
    Tooltip: Tooltip.extend({
      // Как системные подсказки macOS: рамка и тень (цвета — styles.css)
      defaultProps: { openDelay: 450, withArrow: false, multiline: true, maw: 260, fz: "xs", radius: "sm" },
    }),
    Drawer: Drawer.extend({ defaultProps: { position: "right" } }),
    // Mantine по умолчанию minRange = 10 и step = 1: запретило бы отрезки короче 10 с
    RangeSlider: RangeSlider.extend({ defaultProps: { minRange: 1, step: 0.1 } }),
  },
});
