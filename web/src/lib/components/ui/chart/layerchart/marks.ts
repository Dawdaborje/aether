/** Click and Enter/Space on a mark, with its accessible name. */
export function act(label: string, pick: () => void) {
	return {
		role: 'button',
		tabindex: 0,
		'data-part': 'chart.mark',
		'aria-label': label,
		class: 'cursor-pointer outline-none focus-visible:opacity-70',
		onclick: pick,
		onkeydown: (e: KeyboardEvent) => (e.key === 'Enter' || e.key === ' ') && pick()
	};
}

interface Tooltip {
	show(e: PointerEvent, data: unknown): void;
	hide(): void;
}

/** Show `text` in the chart's manual tooltip while the pointer is over a mark. */
export function hover(tooltip: Tooltip, text: string) {
	const show = (e: PointerEvent) => tooltip.show(e, { tip: text });
	return { onpointerenter: show, onpointermove: show, onpointerleave: () => tooltip.hide() };
}
