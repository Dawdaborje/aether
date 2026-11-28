<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import type { EditProblem, ThemeEdit } from '$lib/theme/customizeApi';
	import {
		TOKEN_SECTIONS,
		appControls,
		clearPath,
		parseControlValue,
		readPath,
		writePath,
		type TokenControl,
		type TokenSection
	} from '$lib/theme/tokenGroups';

	/**
	 * Controls for the theme groups beyond colours, radius, fonts and density: corners, type,
	 * shadows, motion, focus, fields, tables and per-app colours. Each section folds away; a
	 * value left empty keeps the theme's own.
	 */

	let {
		doc = $bindable(),
		base,
		problems = []
	}: {
		doc: ThemeEdit;
		base: Record<string, unknown> | undefined;
		problems?: EditProblem[];
	} = $props();

	const sections = $derived.by(() => {
		const apps = appControls(base);
		return apps ? [...TOKEN_SECTIONS, apps] : TOKEN_SECTIONS;
	});

	const idOf = (control: TokenControl) => `tok-${control.path.join('-')}`;
	const pointer = (control: TokenControl) => `/${control.path.join('/')}`;

	function current(control: TokenControl): string {
		const value = readPath(doc, control.path) ?? readPath(base, control.path);
		return value === undefined || value === null ? '' : String(value);
	}

	const edited = (control: TokenControl) => readPath(doc, control.path) !== undefined;
	const editedCount = (section: TokenSection) => section.controls.filter(edited).length;

	function change(control: TokenControl, raw: string) {
		doc = raw.trim()
			? writePath(doc, control.path, parseControlValue(control, raw))
			: clearPath(doc, control.path);
	}

	function reset(control: TokenControl) {
		doc = clearPath(doc, control.path);
	}

	const problemAt = (control: TokenControl) =>
		problems.find((p) => p.path === pointer(control))?.message;
	const sectionProblems = (section: TokenSection) =>
		problems.filter((p) => p.path.startsWith(`/${section.group}/`)).length;
</script>

<div class="space-y-2">
	{#each sections as section (section.group)}
		{@const count = editedCount(section)}
		{@const refused = sectionProblems(section)}
		<details class="group rounded-md border border-border bg-card" open={refused > 0}>
			<summary
				class="flex cursor-pointer list-none items-center justify-between gap-2 px-4 py-3 text-sm font-semibold"
			>
				<span>{section.title}</span>
				<span class="text-xs font-normal text-muted-foreground">
					{#if refused}<span class="text-destructive">{refused} refused</span> ·
					{/if}{count ? `${count} changed` : 'theme values'}
				</span>
			</summary>
			<div class="space-y-3 border-t border-border px-4 py-3">
				<p class="text-xs text-muted-foreground">{section.description}</p>
				<div class="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
					{#each section.controls as control (control.path.join('.'))}
						{@const problem = problemAt(control)}
						<div class="space-y-1">
							<Label for={idOf(control)} class="text-xs capitalize">{control.label}</Label>
							<div class="flex items-center gap-1.5">
								{#if control.options}
									<NativeSelect
										id={idOf(control)}
										class="h-8 text-sm"
										value={current(control)}
										aria-invalid={problem ? 'true' : undefined}
										onchange={(event) => change(control, event.currentTarget.value)}
									>
										<NativeSelectOption value="">Theme value</NativeSelectOption>
										{#each control.options as option (option)}
											<NativeSelectOption value={option}>{option}</NativeSelectOption>
										{/each}
									</NativeSelect>
								{:else}
									<Input
										id={idOf(control)}
										class="h-8 font-mono text-xs"
										placeholder={control.hint}
										value={current(control)}
										aria-invalid={problem ? 'true' : undefined}
										onchange={(event) => change(control, event.currentTarget.value)}
									/>
								{/if}
								{#if edited(control)}
									<Button
										size="sm"
										variant="ghost"
										class="h-8 px-2 text-xs"
										title="Use the theme's value"
										onclick={() => reset(control)}>Reset</Button
									>
								{/if}
							</div>
							{#if problem}
								<p class="text-xs text-destructive">{problem}</p>
							{/if}
						</div>
					{/each}
				</div>
			</div>
		</details>
	{/each}
</div>
