declare const document: Document;
declare const location: Location;
declare const console: Console;
declare const localStorage: Storage;
declare const sessionStorage: Storage;
declare function requestAnimationFrame(callback: FrameRequestCallback): number;
declare function cancelAnimationFrame(handle: number): void;
declare function dispatchEvent(event: Event): boolean;
declare function reportError(error: unknown): void;
declare function alert(message?: unknown): void;
declare function confirm(message?: string): boolean;
declare function prompt(message?: string, initial?: string): string | null;

type FrameRequestCallback = (time: number) => void;

interface Window {
  innerWidth: number;
  innerHeight: number;
  devicePixelRatio: number;
  document: Document;
  location: Location;
  localStorage: Storage;
  sessionStorage: Storage;
}

interface EventTarget {
  addEventListener(type: string, callback: EventListenerOrEventListenerObject | null, options?: AddEventListenerOptions | boolean): void;
  dispatchEvent(event: Event): boolean;
  removeEventListener(type: string, callback: EventListenerOrEventListenerObject | null, options?: EventListenerOptions | boolean): void;
}

interface Document {
  title: string;
  body: HTMLElement;
  hidden: boolean;
  cookie: string;
  getElementById(id: string): HTMLElement | null;
  querySelector(selector: string): Element | null;
  createElement(tag: string): HTMLElement;
}

declare const HTMLElement: {
  readonly prototype: HTMLElement;
  new (): HTMLElement;
};

interface HTMLElement {
  id: string;
  className: string;
  innerHTML: string;
  innerText: string;
  textContent: string | null;
  clientWidth: number;
  clientHeight: number;
  hidden: boolean;
  click(): void;
  setAttribute(name: string, value: string): void;
  getAttribute(name: string): string | null;
}

interface Element {
  id: string;
  className: string;
  innerHTML: string;
  textContent: string | null;
}

interface Location {
  href: string;
  pathname: string;
  search: string;
  hash: string;
  reload(): void;
}

interface Console {
  log(...items: unknown[]): void;
  warn(...items: unknown[]): void;
  error(...items: unknown[]): void;
}

interface Storage {
  length: number;
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
  clear(): void;
}
