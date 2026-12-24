/** The trial for Samsung sends nothing anywhere: errors stay on the screen. */
export function init(): void {}
export function captureException(error: unknown): void { console.error(error) }
export function captureMessage(message: string): void { console.log(message) }
export function addBreadcrumb(): void {}
export function setTag(): void {}
export function setUser(): void {}
export function setContext(): void {}
export function flush(): Promise<boolean> { return Promise.resolve(true) }
export function withScope(callback: (scope: unknown) => void): void {
  callback({ setTag() {}, setExtra() {}, setContext() {}, setLevel() {} })
}
