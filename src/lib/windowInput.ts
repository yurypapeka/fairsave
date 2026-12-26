// Текст мимо поля ссылки: ⌘V / Ctrl+V где угодно, вставка и ссылка, перетащенная из браузера.
import { useHotkeys } from "@mantine/hooks";
import { useEffect, useRef, useState } from "react";
import { textFromDrop } from "./url";

/** Куда уходит текст мимо поля (actions useFairSave). */
export interface WindowInput {
  pasteFromClipboard: () => unknown;
  /** Вставка вне поля: событие paste уже несёт текст */
  pasteText: (text: string) => void;
  dropText: (text: string) => void;
}

function isTextTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  return el.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(el.tagName);
}

/**
 * Меню страницы по правому щелчку: «Перезагрузить» в нём рвёт задание. У поля и у выделенного текста меню своё —
 * с «Вставить» и «Скопировать», его не трогаем.
 */
export function hidePageMenu(e: MouseEvent) {
  const el = e.target;
  if (el instanceof HTMLInputElement && el.type === "text" && !el.readOnly) return;
  const selection = getSelection();
  const at = document.caretRangeFromPoint(e.clientX, e.clientY);
  if (at && selection && !selection.isCollapsed) {
    if (selection.getRangeAt(0).isPointInRange(at.startContainer, at.startOffset)) return;
  }
  e.preventDefault();
}

/** Слушает окно; true — над окном тащат что-то (поле ссылки подсвечено). */
export function useWindowInput(input: WindowInput): boolean {
  const [dragOver, setDragOver] = useState(false);

  // ⌘V / Ctrl+V где угодно вне поля — ссылка из буфера
  useHotkeys([["mod+V", () => void input.pasteFromClipboard(), { preventDefault: false }]]);
  useEffect(() => {
    const onPaste = (e: ClipboardEvent) => {
      if (isTextTarget(e.target)) return;
      const text = e.clipboardData?.getData("text");
      if (text) {
        e.preventDefault();
        input.pasteText(text);
      }
    };
    document.addEventListener("paste", onPaste);
    return () => document.removeEventListener("paste", onPaste);
  }, [input]);

  // Ссылка, перетащенная из браузера: dragDropEnabled: false у окна Tauri — обычный HTML5 drop
  const dragDepth = useRef(0);
  useEffect(() => {
    const over = (e: DragEvent) => {
      if (!e.dataTransfer) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "link";
    };
    const enter = (e: DragEvent) => {
      if (!e.dataTransfer) return;
      dragDepth.current += 1;
      setDragOver(true);
    };
    const leave = () => {
      dragDepth.current = Math.max(0, dragDepth.current - 1);
      if (dragDepth.current === 0) setDragOver(false);
    };
    const drop = (e: DragEvent) => {
      e.preventDefault();
      dragDepth.current = 0;
      setDragOver(false);
      const text = textFromDrop(e.dataTransfer);
      if (text) input.dropText(text);
    };
    window.addEventListener("dragover", over);
    window.addEventListener("dragenter", enter);
    window.addEventListener("dragleave", leave);
    window.addEventListener("drop", drop);
    return () => {
      window.removeEventListener("dragover", over);
      window.removeEventListener("dragenter", enter);
      window.removeEventListener("dragleave", leave);
      window.removeEventListener("drop", drop);
    };
  }, [input]);

  return dragOver;
}
