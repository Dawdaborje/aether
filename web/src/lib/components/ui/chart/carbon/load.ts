// Carbon Charts and its stylesheet load once, the first time a Carbon chart is shown; pages
// without one never fetch them.
let loading: Promise<Record<string, unknown>> | null = null;

export function loadCarbon(): Promise<Record<string, unknown>> {
	loading ??= Promise.all([
		import('@carbon/charts-svelte'),
		import('@carbon/charts-svelte/styles.css')
	]).then(([lib]) => lib as unknown as Record<string, unknown>);
	return loading;
}
