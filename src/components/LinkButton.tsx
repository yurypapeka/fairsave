// Действие ссылкой — Anchor Mantine кнопкой (mantine.dev/core/anchor) кеглем своей строки.
import { Anchor } from "@mantine/core";
import type { ReactNode } from "react";
import classes from "./LinkButton.module.css";

export function LinkButton({
  className,
  children,
  ...rest
}: {
  disabled?: boolean;
  onClick: () => void;
  "aria-label"?: string;
  /** Место и кегль — у того, кто ставит ссылку */
  className?: string;
  children: ReactNode;
}) {
  return (
    <Anchor
      inherit
      component="button"
      type="button"
      className={className ? `${classes.link} ${className}` : classes.link}
      {...rest}
    >
      {children}
    </Anchor>
  );
}
