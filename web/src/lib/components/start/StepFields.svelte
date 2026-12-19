<script lang="ts">
	import { choose, type Answers, type StepField, type StepOption } from '$lib/auth/startSteps';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { SearchPicker } from '$lib/components/ui/search-picker';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import SvgIcon from './SvgIcon.svelte';

	/** The questions of one step, whatever they are. */
	let { fields, answers = $bindable() }: { fields: StepField[]; answers: Answers } = $props();

	/** More options than this are searched rather than laid out. */
	const FEW = 10;
	const set = (field: StepField, value: unknown) => (answers = choose(answers, field, value));
	const picked = (field: StepField) => (answers[field.id] as string[] | undefined) ?? [];
	const text = (field: StepField) => String(answers[field.id] ?? '');
</script>

{#snippet option(one: StepOption)}
	{#if one.icon}<SvgIcon svg={one.icon} class="size-5" />{/if}
	<span class="min-w-0">
		<span class="block font-medium">{one.label}</span>
		{#if one.words}<span class="block text-muted-foreground">{one.words}</span>{/if}
	</span>
{/snippet}

{#snippet help(field: StepField)}
	{#if field.help}<p id="start-{field.id}-help" class="text-sm text-muted-foreground">
			{field.help}
		</p>{/if}
{/snippet}

{#each fields as field (field.id)}
	{@const id = `start-${field.id}`}
	{@const described = field.help ? `${id}-help` : undefined}
	{#if field.type === 'switch'}
		<div class="flex items-start justify-between gap-4">
			<div>
				<Label for={id}>{field.label}</Label>
				{@render help(field)}
			</div>
			<Switch
				{id}
				aria-describedby={described}
				bind:checked={() => answers[field.id] === true, (on) => set(field, on)}
			/>
		</div>
	{:else if field.type === 'choice' && (field.options?.length ?? 0) > FEW}
		<div class="space-y-2">
			<SearchPicker
				{id}
				label={field.label}
				entityLabel="choices"
				class="w-full"
				items={(field.options ?? []).map(({ id, label }) => ({ id, label }))}
				bind:value={() => text(field) || null, (value) => set(field, value ?? '')}
			/>
			{@render help(field)}
		</div>
	{:else if field.type === 'choice' || field.type === 'choices'}
		{@const many = field.type === 'choices'}
		<fieldset class="space-y-2" aria-describedby={described}>
			<legend class="text-sm font-medium">{field.label}</legend>
			{@render help(field)}
			{#each field.options ?? [] as one (one.id)}
				<label
					class="flex cursor-pointer items-center gap-3 rounded-lg border border-border bg-card p-3 text-sm hover:bg-accent has-checked:border-primary has-focus-visible:ring-2 has-focus-visible:ring-ring"
				>
					{#if many}
						<input
							type="checkbox"
							checked={picked(field).includes(one.id)}
							onchange={(event) =>
								set(
									field,
									event.currentTarget.checked
										? [...picked(field), one.id]
										: picked(field).filter((id) => id !== one.id)
								)}
						/>
					{:else}
						<input
							type="radio"
							name={id}
							value={one.id}
							required={field.required}
							checked={answers[field.id] === one.id}
							onchange={() => set(field, one.id)}
						/>
					{/if}
					{@render option(one)}
				</label>
			{/each}
		</fieldset>
	{:else}
		<div class="space-y-2">
			<Label for={id}>{field.label}</Label>
			{#if field.type === 'long_text'}
				<Textarea
					{id}
					maxlength={2000}
					required={field.required}
					aria-describedby={described}
					bind:value={() => text(field), (value) => set(field, value)}
				/>
			{:else if field.type === 'number'}
				<Input
					{id}
					type="number"
					step="any"
					required={field.required}
					aria-describedby={described}
					value={text(field)}
					oninput={(event) => {
						const value = event.currentTarget.valueAsNumber;
						set(field, Number.isNaN(value) ? null : value);
					}}
				/>
			{:else}
				<Input
					{id}
					maxlength={200}
					required={field.required}
					aria-describedby={described}
					bind:value={() => text(field), (value) => set(field, value)}
				/>
			{/if}
			{@render help(field)}
		</div>
	{/if}
{/each}
