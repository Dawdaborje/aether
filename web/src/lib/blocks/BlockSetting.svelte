<script lang="ts" module>
	export interface Choice {
		value: string;
		label: string;
	}
	/** One setting of a block or of the look, as the plugin describes it. */
	export interface Setting {
		name: string;
		label: string;
		type:
			| 'text'
			| 'longtext'
			| 'number'
			| 'color'
			| 'choice'
			| 'boolean'
			| 'picture'
			| 'link'
			| 'background'
			| 'table';
		options?: Choice[];
		/** `text`: the most letters. `number`: the largest. `picture`: the longest side in pixels. */
		max?: number;
		min?: number;
		/** For a `table`: its largest size. `max` is then the most letters in a cell. */
		rows?: number;
		columns?: number;
		/** For a `link`: the kinds offered; one with `options` is chosen from a list, others are typed. */
		kinds?: (Choice & { options?: Choice[]; hint?: string })[];
		help?: string;
	}
	export interface Picture {
		id: string;
		name: string;
	}
</script>

<script lang="ts">
	import Self from './BlockSetting.svelte';
	import BlockTableSetting from './BlockTableSetting.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { Textarea } from '$lib/components/ui/textarea';

	let {
		setting,
		value,
		pictures,
		picture,
		change,
		upload
	}: {
		setting: Setting;
		value: unknown;
		pictures: Picture[];
		picture: (id: string) => string | null;
		/** `undefined` takes the setting away. `step`: this change is undone by itself, not with the typing before it. */
		change: (value: unknown, step?: boolean) => void;
		/** Keeps a file as a picture; answers its id, or null when it was refused. */
		upload: (file: File, side: number) => Promise<string | null>;
	} = $props();

	const id = $props.id();
	const parts = $derived((value ?? {}) as Record<string, unknown>);
	const kind = $derived(setting.kinds?.find((k) => k.value === parts.kind));
	let busy = $state(false);

	async function pickFile(event: Event & { currentTarget: HTMLInputElement }) {
		const input = event.currentTarget;
		const file = input.files?.[0];
		if (!file) return;
		busy = true;
		const made = await upload(file, setting.max ?? 1200);
		busy = false;
		input.value = '';
		if (made) change(made);
	}
</script>

<div class="flex flex-col gap-1.5">
	{#if setting.type === 'boolean'}
		<label class="flex items-center gap-2 text-sm font-medium">
			<Checkbox checked={value === true} onCheckedChange={(on) => change(on === true)} />
			{setting.label}
		</label>
	{:else}
		<label class="text-sm font-medium" for={id}>{setting.label}</label>
		{#if setting.type === 'longtext'}
			<Textarea
				{id}
				rows={4}
				maxlength={setting.max}
				value={String(value ?? '')}
				oninput={(e) => change(e.currentTarget.value)}
			/>
		{:else if setting.type === 'number'}
			<input
				{id}
				type="range"
				min={setting.min ?? 0}
				max={setting.max ?? 100}
				value={Number(value ?? 0)}
				oninput={(e) => change(e.currentTarget.valueAsNumber)}
			/>
		{:else if setting.type === 'color'}
			<div class="flex items-center gap-2">
				<input
					{id}
					type="color"
					class="h-9 w-14 cursor-pointer rounded border border-border bg-transparent"
					value={String(value ?? '#000000')}
					oninput={(e) => change(e.currentTarget.value)}
				/>
				<span class="text-xs text-muted-foreground">{value ?? 'As the page'}</span>
			</div>
		{:else if setting.type === 'choice'}
			<NativeSelect
				{id}
				value={String(value ?? setting.options?.[0]?.value ?? '')}
				onchange={(e) => change(e.currentTarget.value)}
			>
				{#each setting.options ?? [] as option (option.value)}
					<NativeSelectOption value={option.value}>{option.label}</NativeSelectOption>
				{/each}
			</NativeSelect>
		{:else if setting.type === 'picture'}
			<div class="grid grid-cols-3 gap-2" role="group" aria-label={setting.label}>
				{#each pictures as p (p.id)}
					{@const url = picture(p.id)}
					<button
						type="button"
						title={p.name}
						aria-label={p.name}
						aria-pressed={value === p.id}
						class="aspect-square overflow-hidden rounded border-2 border-border aria-pressed:border-primary"
						onclick={() => change(p.id)}
					>
						{#if url}<img src={url} alt="" class="size-full object-contain" />{/if}
					</button>
				{/each}
			</div>
			<input
				{id}
				type="file"
				accept="image/png,image/jpeg,image/webp,image/svg+xml"
				class="w-full text-xs"
				disabled={busy}
				onchange={pickFile}
			/>
		{:else if setting.type === 'link'}
			<NativeSelect
				{id}
				value={String(parts.kind ?? '')}
				onchange={(e) => {
					const next = setting.kinds?.find((k) => k.value === e.currentTarget.value);
					change({ kind: next?.value, value: next?.options?.[0]?.value ?? '' });
				}}
			>
				{#each setting.kinds ?? [] as k (k.value)}
					<NativeSelectOption value={k.value}>{k.label}</NativeSelectOption>
				{/each}
			</NativeSelect>
			{#if kind?.options}
				<NativeSelect
					aria-label={kind.label}
					value={String(parts.value ?? '')}
					onchange={(e) => change({ kind: kind.value, value: e.currentTarget.value })}
				>
					{#each kind.options as option (option.value)}
						<NativeSelectOption value={option.value}>{option.label}</NativeSelectOption>
					{/each}
				</NativeSelect>
			{:else if kind}
				<Input
					aria-label={kind.label}
					placeholder={kind.hint}
					value={String(parts.value ?? '')}
					oninput={(e) => change({ kind: kind.value, value: e.currentTarget.value.trim() })}
				/>
			{/if}
		{:else if setting.type === 'table'}
			<BlockTableSetting {setting} {value} {change} />
		{:else if setting.type === 'background'}
			<NativeSelect
				{id}
				value={String(parts.kind ?? 'color')}
				onchange={(e) =>
					change(
						e.currentTarget.value === 'image'
							? { kind: 'image', image: pictures[0]?.id ?? '', dim: 40 }
							: { kind: 'color', color: '#e0f2fe' }
					)}
			>
				<NativeSelectOption value="color">A colour</NativeSelectOption>
				<NativeSelectOption value="image">A picture</NativeSelectOption>
			</NativeSelect>
			{#each parts.kind === 'image' ? [{ name: 'image', label: 'Background picture', type: 'picture', max: 1600 }, { name: 'dim', label: 'Darken', type: 'number', max: 90 }] : [{ name: 'color', label: 'Background colour', type: 'color' }] as part (part.name)}
				<Self
					setting={part as Setting}
					value={parts[part.name]}
					{pictures}
					{picture}
					{upload}
					change={(next) => change({ ...parts, [part.name]: next })}
				/>
			{/each}
		{:else}
			<Input
				{id}
				maxlength={setting.max}
				value={String(value ?? '')}
				oninput={(e) => change(e.currentTarget.value)}
			/>
		{/if}
		{#if setting.type === 'color' && value && setting.help === 'optional'}
			<Button size="sm" variant="ghost" class="self-start" onclick={() => change(undefined)}
				>Use the page's colour</Button
			>
		{:else if setting.help && setting.help !== 'optional'}
			<p class="text-xs text-muted-foreground">{setting.help}</p>
		{/if}
	{/if}
</div>
