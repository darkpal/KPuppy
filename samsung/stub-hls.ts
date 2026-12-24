/** The TV plays HLS by itself: hls.js is left out. */
export default class Hls {
  static Events: Record<string, string> = {}
  static ErrorTypes: Record<string, string> = {}
  static ErrorDetails: Record<string, string> = {}
  static isSupported(): boolean { return false }
  on(): void {}
  off(): void {}
  loadSource(): void {}
  attachMedia(): void {}
  startLoad(): void {}
  recoverMediaError(): void {}
  destroy(): void {}
}
