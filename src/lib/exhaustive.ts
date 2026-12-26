/**
 * Проверка полноты switch: если в contract.ts появится новый вид отказа,
 * фаза или действие, TypeScript не соберёт окно, пока его не обработают.
 */
export function assertNever(value: never): never {
  throw new Error(`Необработанный вариант: ${JSON.stringify(value)}`);
}
