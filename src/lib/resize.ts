import { type DependencyList, type RefObject, useCallback, useEffect, useLayoutEffect, useState } from "react";

/**
 * Замер по размеру элементов: сразу — в layout-эффекте, до кадра (подогнанный текст не мелькает
 * неподогнанным), и заново, когда размер меняется (окно тянут, догрузился шрифт). deps — то, от
 * чего зависит сам замер (текст).
 */
export function useResizeObserver(refs: RefObject<Element | null>[], measure: () => void, deps: DependencyList): void {
  useLayoutEffect(() => {
    const els = refs.map((r) => r.current).filter((e) => e !== null);
    if (!els.length) return;
    measure();
    const ro = new ResizeObserver(measure);
    for (const e of els) ro.observe(e);
    return () => ro.disconnect();
    // Зависимости — у того, кто зовёт хук
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, deps);
}

/**
 * Черты у прокручиваемого содержимого окна: moreAbove — что-то уехало под поле ссылки, moreBelow —
 * ниже нижней панели есть ещё. scrollbar — ширина полосы прокрутки: стилизованный
 * ::-webkit-scrollbar в WKWebView и WebView2 — классическая полоса в 8 px, на неё уменьшается
 * правый отступ содержимого. measure — и на прокрутку.
 */
export function useScrollEdges(ref: RefObject<HTMLElement | null>) {
  const [moreBelow, setMoreBelow] = useState(false);
  const [moreAbove, setMoreAbove] = useState(false);
  const [scrollbar, setScrollbar] = useState(0);
  const measure = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    setMoreBelow(el.scrollHeight - el.scrollTop - el.clientHeight > 1);
    setMoreAbove(el.scrollTop > 0);
    setScrollbar(Math.max(0, el.offsetWidth - el.clientWidth));
  }, [ref]);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    measure();
    const ro = new ResizeObserver(measure);
    // Высоту содержимого меняют его дети, а у каждого экрана они свои: сменились — наблюдаем новых
    const watch = () => {
      ro.disconnect();
      ro.observe(el);
      for (const child of Array.from(el.children)) ro.observe(child);
    };
    watch();
    const mo = new MutationObserver(watch);
    mo.observe(el, { childList: true });
    return () => {
      mo.disconnect();
      ro.disconnect();
    };
  }, [ref, measure]);
  return { moreAbove, moreBelow, scrollbar, measure };
}
