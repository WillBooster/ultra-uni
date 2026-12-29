/** Longest platform, store or format name. */
export const MAX_NAME_LENGTH = 60;

/** Lookup key: case, spaces and punctuation ignored. */
const key = (s: string) => s.toLowerCase().replace(/[^a-z0-9]/g, "");

/** Canonical name, then the other ways people (and IGDB) write it. */
const platforms: [string, ...string[]][] = [
  ["PC", "PC (Microsoft Windows)", "PC (Windows)", "Windows", "Win", "Microsoft Windows"],
  ["Mac", "macOS", "Mac OS", "Macintosh"],
  ["Linux", "PC (Linux)"],
  ["Steam Deck", "Deck"],
  ["PlayStation 5", "PS5", "Sony PlayStation 5"],
  ["PlayStation 4", "PS4", "Sony PlayStation 4"],
  ["PlayStation 3", "PS3", "Sony PlayStation 3"],
  ["PlayStation 2", "PS2", "Sony PlayStation 2"],
  ["PlayStation", "PS1", "PSX", "PSOne", "Sony PlayStation"],
  ["PlayStation Vita", "PS Vita", "Vita", "PSV", "Sony PlayStation Vita"],
  ["PlayStation Portable", "PSP", "Sony PlayStation Portable"],
  ["Xbox Series X|S", "Xbox Series X", "Xbox Series S", "Xbox Series", "XSX", "XSS", "Series X", "Microsoft Xbox Series"],
  ["Xbox One", "XB1", "XBO", "Microsoft Xbox One"],
  ["Xbox 360", "X360", "Microsoft Xbox 360"],
  ["Xbox", "Original Xbox", "Microsoft Xbox"],
  ["Nintendo Switch 2", "Switch 2", "NS2"],
  ["Nintendo Switch", "Switch", "NS", "NSW"],
  ["Wii U", "WiiU", "Nintendo Wii U"],
  ["Wii", "Nintendo Wii"],
  ["Nintendo 3DS", "3DS", "New Nintendo 3DS"],
  ["Nintendo DS", "DS", "NDS"],
  ["GameCube", "Nintendo GameCube", "NGC", "GC"],
  ["Nintendo 64", "N64"],
  ["Super Nintendo", "SNES", "Super Nintendo Entertainment System", "Super Famicom"],
  ["NES", "Nintendo Entertainment System", "Famicom"],
  ["Game Boy Advance", "GBA", "Nintendo Game Boy Advance"],
  ["Game Boy Color", "GBC", "Nintendo Game Boy Color"],
  ["Game Boy", "GB", "Nintendo Game Boy"],
  ["iOS", "iPhone", "iPad"],
  ["Android"],
  ["Meta Quest", "Oculus Quest", "Quest", "Meta Quest 2", "Meta Quest 3"],
];

const canonical = new Map(platforms.flatMap(([name, ...aliases]) => [name, ...aliases].map((a) => [key(a), name] as const)));

/**
 * One name per platform, so "PS5" and "PlayStation 5" filter together.
 * Unknown platforms keep what was typed, trimmed.
 */
export function normalizePlatform(name: string): string {
  const trimmed = name.trim().replace(/\s+/g, " ");
  return canonical.get(key(trimmed)) ?? trimmed;
}

/** Normalized, without duplicates, in order. */
export const normalizePlatforms = (names: string[]) => [...new Set(names.map(normalizePlatform).filter(Boolean))];

/** Every known platform's canonical name, for pickers. */
export const platformNames: readonly string[] = platforms.map(([name]) => name);
