declare class Map<K = any, V = any> {
  readonly size: number;
  get(key: K): V | undefined;
  set(key: K, value: V): this;
  has(key: K): boolean;
  delete(key: K): boolean;
  clear(): void;
}

declare class Set<T> {
  readonly size: number;
  add(value: T): this;
  has(value: T): boolean;
  delete(value: T): boolean;
  clear(): void;
}

interface Math {
  min(this: void, ...values: number[]): number;
  max(this: void, ...values: number[]): number;
}

declare var Math: Math;
