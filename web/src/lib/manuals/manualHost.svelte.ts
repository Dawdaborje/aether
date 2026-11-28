/**
 * The page manual's open state, and the check that a manual button can be seen. Every mounted
 * `ManualButton` registers here; when none of them is visible (a theme hid it, the `bare` layout has
 * none), `ManualFab` shows a floating button instead.
 */
class ManualHost {
	open = $state(false);
	/** Whether at least one registered button passed its last check. */
	anyVisible = $state(false);
	#buttons = new Set<HTMLElement>();

	toggle() {
		this.open = !this.open;
	}

	/** Register a button; returns the function that removes it. */
	register(element: HTMLElement): () => void {
		this.#buttons.add(element);
		this.check();
		return () => {
			this.#buttons.delete(element);
			this.check();
		};
	}

	check() {
		this.anyVisible = [...this.#buttons].some(isShown);
	}
}

/** Drawn, not hidden by CSS or opacity, with a size, and at least partly inside the viewport. */
export function isShown(element: HTMLElement): boolean {
	if (!element.isConnected) return false;
	if (
		typeof element.checkVisibility === 'function' &&
		!element.checkVisibility({ checkOpacity: true, checkVisibilityCSS: true })
	)
		return false;
	const box = element.getBoundingClientRect();
	if (box.width <= 0 || box.height <= 0) return false;
	return box.right > 0 && box.bottom > 0 && box.left < window.innerWidth && box.top < window.innerHeight;
}

export const manualHost = new ManualHost();
