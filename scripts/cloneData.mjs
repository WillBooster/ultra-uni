const prototype = Object.getPrototypeOf(Uint32Array.prototype);
const getter = (property) => Object.getOwnPropertyDescriptor(prototype, property).get;
const tag = getter(Symbol.toStringTag);
const buffer = getter('buffer');
const offset = getter('byteOffset');
const length = getter('length');

export function cloneData(files) {
  if (!files || typeof files !== 'object' || Array.isArray(files))
    throw new TypeError('Expected a map of project files');
  const views = Object.create(null);
  for (const path of Object.keys(files)) {
    const data = files[path];
    if (tag.call(data) !== 'Uint32Array') throw new TypeError('Expected Uint32Array clone data');
    views[path] = new Uint32Array(buffer.call(data), offset.call(data), length.call(data));
  }
  return views;
}
