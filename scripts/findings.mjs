import { groupBy } from './groupBy.mjs';

// A name is hard to spot in a longer line, and searching a minified line for every finding takes quadratic time.
const maxSearchedLine = 200;
const quoted = /`([^`]+)`|'([^']+)'/gu;

/** Keep what the output needs of each finding, so that the sources can be released. */
export function locateFindings(file, source, findings) {
  if (findings.length === 0) return [];
  const lines = source.split(/\r?\n/u);
  return findings.map(({ rule, code, severity, message, fix, start }) => {
    const quotedTexts = quotedNames(message);
    // A literal `$1` would read as a placeholder, so such a message states its names itself.
    const names = /\$\d/u.test(message) ? [] : quotedTexts;
    const at = hasObviousColumn(lines[start.line - 1] ?? '', start.column - 1, quotedTexts)
      ? `${start.line}`
      : `${start.line}:${start.column}`;
    return { file, rule: rule ?? code, severity, fix, message, names, at };
  });
}

/** Map each file to lines that each list the places of one message. A message is stated where it first occurs. */
export function describeFindings(findings) {
  const messages = sharedMessages(findings);
  const stated = new Set();
  return new Map(
    [...groupBy(findings, ({ file }) => file)].map(([file, members]) => {
      const rows = nestedGroups(members, [({ rule }) => rule, messageKey, ({ fix }) => fix]);
      const lines = rows.map((row) => {
        const message = messages.get(messageKey(row[0]));
        const text = stated.has(message) ? '' : `: ${message.text}`;
        stated.add(message);
        return ` ${label(row[0], message)} ${row.map((finding) => location(finding, message)).join(', ')}${text}`;
      });
      return [file, lines];
    })
  );
}

function nestedGroups(items, [keyOf, ...rest]) {
  if (!keyOf) return [items];
  return [...groupBy(items, keyOf).values()].flatMap((group) => nestedGroups(group, rest));
}

function quotedNames(message) {
  return [...new Set(Array.from(message.matchAll(quoted), (match) => match[1] ?? match[2]))];
}

/** Whether the finding starts where the names first occur in the line, or at its first code if none of them occurs. */
function hasObviousColumn(line, index, names) {
  if (line.length > maxSearchedLine) return false;
  const places = names.map((name) => line.indexOf(name)).filter((place) => place !== -1);
  if (places.length === 0) return line.search(/\S/u) === index;
  return places.every((place) => place === index);
}

function sharedMessages(findings) {
  const messages = new Map();
  for (const members of groupBy(findings, ({ rule }) => rule).values()) {
    const groups = groupBy(members, messageKey);
    let number = 0;
    for (const [key, group] of groups) {
      number++;
      const [{ message, names }] = group;
      const varying = [...names.keys()].filter(
        (index) => hasLineBreak(names[index]) || group.some((other) => other.names[index] !== names[index])
      );
      const text = placeholders(message, names, varying);
      messages.set(key, {
        suffix: groups.size > 1 ? `#${number}` : '',
        varying,
        text: hasLineBreak(text) ? JSON.stringify(text) : text,
      });
    }
  }
  return messages;
}

function messageKey({ rule, message, names }) {
  // The number of names separates a placeholder from the same text in a message without names.
  return JSON.stringify([rule, names.length, placeholders(message, names, [...names.keys()])]);
}

function placeholders(message, names, varying) {
  return message.replaceAll(quoted, (match, first, second) => {
    const position = varying.indexOf(names.indexOf(first ?? second));
    return position === -1 ? match : `${match[0]}$${position + 1}${match.at(-1)}`;
  });
}

function label({ rule, severity, fix }, { suffix }) {
  return `${severity === 'error' ? 'error ' : ''}${rule}${suffix}${fix ? ` [${fix} fix]` : ''}`;
}

function location({ at, names }, { varying }) {
  return [at, ...varying.map((index) => plain(names[index]))].join(' ');
}

function plain(name) {
  if (/^[^\s\d,:`'"][^\s,:`'"]*$/u.test(name)) return name;
  return name.includes('`') || hasLineBreak(name) ? JSON.stringify(name) : `\`${name}\``;
}

function hasLineBreak(text) {
  return /[\n\r]/u.test(text);
}
