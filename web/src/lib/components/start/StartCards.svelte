<script lang="ts">
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import type { SignUpAdmin, StartType, StartWay } from '$lib/auth/signUp';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';
	import { SearchPicker } from '$lib/components/ui/search-picker';
	import { Switch } from '$lib/components/ui/switch';
	import IconPicker from './IconPicker.svelte';

	/** The cards of the start screen, as an administrator edits them. */
	let {
		ways = $bindable(),
		apps,
		many
	}: { ways: StartWay[]; apps: SignUpAdmin['apps']; many: boolean } = $props();

	const labels = $derived(new Map(apps.map((app) => [app.id, app.label])));
	// Where a server holds one organization, nobody makes another: such a card is kept, not shown.
	const shown = $derived(
		ways.map((way, at) => ({ way, at })).filter(({ way }) => many || way.to === 'join')
	);

	function freeId(start: string, taken: string[]) {
		let id = start;
		for (let n = 2; taken.includes(id); n += 1) id = `${start}-${n}`;
		return id;
	}
	function move<T>(list: T[], at: number, by: number) {
		const [one] = list.splice(at, 1);
		list.splice(at + by, 0, one);
	}
	const addWay = () =>
		ways.push({
			id: freeId(
				'card',
				ways.map((way) => way.id)
			),
			label: '',
			words: '',
			icon: '',
			to: 'organization',
			types: [],
			apps: [],
			ask_apps: true
		});
	const addType = (way: StartWay) =>
		(way.types = [
			...(way.types ?? []),
			{
				id: freeId(
					'type',
					(way.types ?? []).map((type) => type.id)
				),
				label: '',
				icon: '',
				apps: []
			}
		]);
</script>

{#snippet order(list: unknown[], at: number, name: string)}
	<Button
		type="button"
		size="icon"
		variant="ghost"
		disabled={at === 0}
		aria-label="Move {name} up"
		onclick={() => move(list, at, -1)}><AppIcon name="chevron-up" /></Button
	>
	<Button
		type="button"
		size="icon"
		variant="ghost"
		disabled={at === list.length - 1}
		aria-label="Move {name} down"
		onclick={() => move(list, at, 1)}><AppIcon name="chevron-down" /></Button
	>
	<Button
		type="button"
		size="icon"
		variant="ghost"
		disabled={(list[at] as StartWay).to === 'join'}
		aria-label="Remove {name}"
		onclick={() => list.splice(at, 1)}><AppIcon name="trash" /></Button
	>
{/snippet}

{#snippet pickApps(of: StartWay | StartType, name: string)}
	<div class="flex flex-wrap items-center gap-2">
		{#each of.apps ?? [] as app (app)}
			<span
				class="inline-flex items-center gap-1 rounded-full border border-border py-0.5 pr-1 pl-3 text-sm"
			>
				{labels.get(app) ?? `${app} (not loaded)`}
				<button
					type="button"
					class="rounded-full p-1 hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
					aria-label="Remove {labels.get(app) ?? app} from {name}"
					onclick={() => (of.apps = of.apps?.filter((one) => one !== app))}
				>
					<AppIcon name="close" class="size-3" />
				</button>
			</span>
		{/each}
		<SearchPicker
			items={apps
				.filter((app) => !of.apps?.includes(app.id))
				.map((app) => ({ id: app.id, label: app.label }))}
			bind:value={
				() => null,
				(id) => {
					if (id) of.apps = [...(of.apps ?? []), id];
				}
			}
			label="Add an app to {name}"
			placeholder="Add an app"
			entityLabel="apps"
		/>
	</div>
{/snippet}

<div class="space-y-3">
	{#each shown as { way, at } (way.id)}
		{@const name = way.label || 'this card'}
		{@const makes = way.to === 'organization'}
		<div class="space-y-4 rounded-md border border-border bg-card p-4">
			<div class="flex items-start gap-3">
				<IconPicker bind:value={way.icon} label="Icon of {name}" />
				<div class="grid flex-1 gap-2 sm:grid-cols-2">
					<Input
						bind:value={way.label}
						maxlength={200}
						placeholder="Name"
						aria-label="Name of the card"
					/>
					<Input
						bind:value={way.words}
						maxlength={200}
						placeholder="A few words"
						aria-label="Words under {name}"
					/>
				</div>
				{#if many}<div class="flex">{@render order(ways, at, name)}</div>{/if}
			</div>
			<p class="text-sm text-muted-foreground">
				{makes
					? 'Creates a new organization. Each app then asks its own questions and gets the answers.'
					: 'Opens the invitation screen.'}
			</p>
			{#if makes}
				<div class="grid gap-3 sm:grid-cols-3">
					<div class="space-y-1">
						<Label for="{way.id}-title">Screen title</Label>
						<Input
							id="{way.id}-title"
							bind:value={way.title}
							maxlength={200}
							placeholder={way.label}
						/>
					</div>
					<div class="space-y-1">
						<Label for="{way.id}-name">The name is called</Label>
						<Input
							id="{way.id}-name"
							bind:value={way.name_label}
							maxlength={200}
							placeholder="Name"
						/>
					</div>
					<div class="space-y-1">
						<Label for="{way.id}-types">The types are called</Label>
						<Input
							id="{way.id}-types"
							bind:value={way.types_label}
							maxlength={200}
							placeholder="What kind is it?"
						/>
					</div>
				</div>
				<div class="space-y-2">
					<p class="text-sm font-medium">Types, and the apps each begins with</p>
					{#each way.types ?? [] as type, index (type.id)}
						<div class="space-y-2 border-l-2 border-border py-1 pl-3">
							<div class="flex items-center gap-2">
								<IconPicker bind:value={type.icon} label="Icon of {type.label || 'this type'}" />
								<Input
									bind:value={type.label}
									maxlength={200}
									placeholder="Name"
									aria-label="Name of the type"
								/>
								<div class="flex">
									{@render order(way.types!, index, type.label || 'this type')}
								</div>
							</div>
							{@render pickApps(type, type.label || 'this type')}
						</div>
					{:else}
						<p class="text-sm text-muted-foreground">No types: everyone begins with these apps.</p>
						{@render pickApps(way, name)}
					{/each}
					<Button type="button" size="sm" variant="outline" onclick={() => addType(way)}
						>Add a type</Button
					>
				</div>
				<div class="flex items-start justify-between gap-4">
					<Label for="{way.id}-ask">Let people change the apps</Label>
					<Switch
						id="{way.id}-ask"
						bind:checked={() => way.ask_apps !== false, (on) => (way.ask_apps = on)}
					/>
				</div>
			{/if}
		</div>
	{/each}
	{#if many}<Button type="button" variant="outline" onclick={addWay}>Add a card</Button>{/if}
</div>
