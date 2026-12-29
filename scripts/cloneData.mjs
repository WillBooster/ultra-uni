const prototype = Object.getPrototypeOf(Uint32Array.prototype);
const getter = (property) => {
  const descriptor = Object.getOwnPropertyDescriptor(prototype, property);
  return (view) => descriptor.get.call(view);
};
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
    if (tag(data) !== 'Uint32Array') throw new TypeError('Expected Uint32Array clone data');
    views[path] = new Uint32Array(buffer(data), offset(data), length(data));
  }
  return views;
}
