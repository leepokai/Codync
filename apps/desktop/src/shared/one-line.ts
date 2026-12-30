/** `text` with each run of line breaks as one space, and none at its ends: a name in a field that wraps (the phones' `OneLine`). */
export const oneLine = (text: string) => text.split(/[\n\v\f\r\u0085\u2028\u2029]+/).filter(Boolean).join(' ')
