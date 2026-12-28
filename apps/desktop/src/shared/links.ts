/** Whether a link opens anywhere (web or mail): a path or other address on the computer stays plain text (#779). URL schemes ignore case. */
export const isWebLink = (url: string) => /^(https?|mailto):/i.test(url)
