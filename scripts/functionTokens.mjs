export function functionTokens({ tokens, functionExtras }, index) {
  if (!Number.isInteger(index) || index < 0 || index >= functionExtras.length) {
    throw new RangeError('Invalid function index');
  }
  const { tokenStart, tokenEnd } = functionExtras[index];
  const result = new Int32Array(tokenEnd - tokenStart);
  const names = new Map();
  for (let i = tokenStart; i < tokenEnd; i++) {
    const symbol = tokens[i];
    if (symbol < 0 && !names.has(symbol)) names.set(symbol, -1 - names.size);
    result[i - tokenStart] = symbol < 0 ? names.get(symbol) : symbol;
  }
  return result;
}
