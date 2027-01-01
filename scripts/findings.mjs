import { groupBy } from './groupBy.mjs';

const quoted = /`([^`]+)`|'([^']+)'/gu;

/** Keep what the output needs of each finding, so that the sources can be released. */
export function locateFindings(file, source, findings) {
  if (findings.length === 0) return [];
  const lines = source.split('\n');
  return findings.map(({ rule, code, severity, message, fix, start }) => {
    const text = message.replaceAll(/\s*\n\s*/gu, ' ');
    const names = quotedNames(text);
    const at = hasObviousColumn(lines[start.line - 1] ?? '', start.column - 1, names)
      ? `${start.line}`
      : `${start.line}:${start.column}`;
    return { file, rule: rule ?? code, severity, fix, message: text, names, at };
  });
}

/** Map each file to one line per message. A message is stated where it first occurs. */
export function describeFindings(findings) {
  const messages = sharedMessages(findings);
  const files = groupBy(findings, ({ file }) => file);
  const stated = new Set();
  return new Map(
    [...files].map(([file, members]) => {
      const groups = groupBy(members, (finding) => messages.get(messageKey(finding)));
      const lines = [...groups].map(([message, group]) => {
        const text = stated.has(message) ? '' : `: ${message.text}`;
        stated.add(message);
        return ` ${message.label} ${group.map((finding) => location(finding, message)).join(', ')}${text}`;
      });
      return [file, lines];
    })
  );
}

function quotedNames(message) {
  // A literal `$1` would read as a placeholder.
  if (/\$\d/u.test(message)) return [];
  return [...new Set(Array.from(message.matchAll(quoted), (match) => match[1] ?? match[2]))];
}

/** Whether the finding starts at the first code of its line or at a name that occurs there once. */
function hasObviousColumn(line, index, names) {
  if (line.search(/\S/u) === index) return true;
  return names.some((name) => line.indexOf(name) === index && line.lastIndexOf(name) === index);
}

function sharedMessages(findings) {
  const messages = new Map();
  const counts = new Map();
  for (const [key, group] of groupBy(findings, messageKey)) {
    const [{ rule, severity, fix, message, names }] = group;
    const varying = names.flatMap((name, index) => (group.some((other) => other.names[index] !== name) ? [index] : []));
    const number = (counts.get(rule) ?? 0) + 1;
    counts.set(rule, number);
    messages.set(key, {
      rule,
      number,
      tags: { prefix: severity === 'error' ? 'error ' : '', suffix: fix ? ` [${fix} fix]` : '' },
      varying,
      text: placeholders(message, names, varying),
    });
  }
  for (const message of messages.values()) {
    const { rule, number, tags } = message;
    message.label = tags.prefix + rule + (counts.get(rule) > 1 ? `#${number}` : '') + tags.suffix;
  }
  return messages;
}

function messageKey({ rule, severity, fix, message, names }) {
  const text = placeholders(message, names, [...names.keys()]);
  // The number of names separates a placeholder from the same text in a message without names.
  return JSON.stringify([rule, severity, fix, names.length, text]);
}

function placeholders(message, names, varying) {
  return message.replaceAll(quoted, (match, first, second) => {
    const position = varying.indexOf(names.indexOf(first ?? second));
    return position === -1 ? match : `${match[0]}$${position + 1}${match.at(-1)}`;
  });
}

function location({ at, names }, { varying }) {
  return [at, ...varying.map((index) => plain(names[index]))].join(' ');
}

function plain(name) {
  if (/^[^\s\d,:`'"][^\s,:`'"]*$/u.test(name)) return name;
  return name.includes('`') ? JSON.stringify(name) : `\`${name}\``;
}
