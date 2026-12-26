// Подпись слева, Switch Mantine справа (mantine.dev/core/switch); щёлкается только подпись, а не
// вся строка до переключателя.
import { Switch } from "@mantine/core";
import { type ReactNode, useId } from "react";
import classes from "./SwitchRow.module.css";

export function SwitchRow({
  label,
  description,
  checked,
  disabled,
  onChange,
  className,
}: {
  label: ReactNode;
  /** Строка под подписью — почему переключатель выключен */
  description?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
  className?: string;
}) {
  const id = useId();
  return (
    <div className={className ? `${classes.row} ${className}` : classes.row}>
      <label className={classes.text} htmlFor={id}>
        <span className={classes.label}>{label}</span>
        {description && <span className={classes.description}>{description}</span>}
      </label>
      <Switch
        id={id}
        className={classes.switch}
        checked={checked}
        disabled={disabled}
        onChange={(e) => onChange(e.currentTarget.checked)}
      />
    </div>
  );
}
