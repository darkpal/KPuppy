import { h, ComponentChildren, FunctionComponent } from 'preact'

/**
 * Minimal `memo` (same technique as preact/compat, without pulling compat into
 * the bundle): skips re-rendering `Component` while `areEqual` holds.
 *
 * On the TV a single D-pad step used to re-render every mounted card. Keep
 * callbacks out of the compared props (pass a stable ref instead), otherwise
 * inline closures from the parent defeat the comparison.
 */
export function memo<P extends object>(
  Component: (props: P) => ComponentChildren,
  areEqual: (prev: P, next: P) => boolean
): FunctionComponent<P> {
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  function Memoed(this: any, props: P) {
    this.shouldComponentUpdate = (nextProps: P) => !areEqual(this.props, nextProps)
    return h(Component as FunctionComponent<P>, props)
  }
  Memoed.displayName = `Memo(${Component.name || 'Component'})`
  return Memoed as unknown as FunctionComponent<P>
}
