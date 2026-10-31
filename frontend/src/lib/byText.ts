/** Text in the order a person expects: TRK-9 before TRK-10. */
export const byText = (a: string, b: string) => a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' })
