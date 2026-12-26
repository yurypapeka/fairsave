import { Component, type ReactNode } from "react";
import { errorText } from "../lib/errorText";

/** Упало ещё раз раньше этого — не вылечилось: перерисовывать дальше бессмысленно */
const AGAIN_MS = 1000;

/**
 * Экран не нарисовался (ошибка в коде окна) — без этого React убирает всё, и окно пустое. onCrash
 * ставит на его место обычный отказ «Сбой на этом компьютере»; не рисуется и он — текст ошибки.
 */
export class CrashGuard extends Component<
  { onCrash: (message: string) => void; children: ReactNode },
  { error: unknown }
> {
  state = { error: null as unknown };
  private crashedAt = -Infinity;

  static getDerivedStateFromError(error: unknown) {
    return { error: error ?? new Error("unknown error") };
  }

  componentDidCatch(error: unknown) {
    const now = performance.now();
    const again = now - this.crashedAt < AGAIN_MS;
    this.crashedAt = now;
    if (again) return;
    this.props.onCrash(errorText(error));
    this.setState({ error: null });
  }

  render() {
    return this.state.error === null ? this.props.children : <pre data-selectable>{errorText(this.state.error)}</pre>;
  }
}
