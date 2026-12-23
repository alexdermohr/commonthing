export interface TextPart {
  text: string;
  href?: string;
}

const WEB_ADDRESS = /https?:\/\/[^\s<>"]+/gi;

/** Splits plain text so that web addresses in it can be followed. */
export function linkedText(text: string): TextPart[] {
  const parts: TextPart[] = [];
  let end = 0;
  for (const match of text.matchAll(WEB_ADDRESS)) {
    // Punctuation after an address belongs to the sentence, not to the link.
    let address = match[0].replace(/[.,;:!?'“”„…]+$/, "");
    if (address.endsWith(")") && !address.includes("("))
      address = address.replace(/\)+[.,;:!?]*$/, "");
    if (!URL.canParse(address)) continue;
    if (match.index > end) parts.push({ text: text.slice(end, match.index) });
    parts.push({ text: address, href: address });
    end = match.index + address.length;
  }
  if (end < text.length) parts.push({ text: text.slice(end) });
  return parts;
}
