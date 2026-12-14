<script lang="ts">
	import * as Dialog from '$lib/components/ui/dialog/index.js';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { companyStore, type CompanyChoice } from '$lib/company/companyStore.svelte';

	let query = $state('');
	// A search box only earns its place once the list is long.
	const searchable = $derived(companyStore.companies.length > 6);
	const shown = $derived(
		companyStore.companies.filter((c) => c.name.toLowerCase().includes(query.trim().toLowerCase()))
	);

	function initials(name: string): string {
		const words = name.trim().split(/\s+/).filter(Boolean);
		return ((words[0]?.[0] ?? '') + (words.length > 1 ? (words[words.length - 1][0] ?? '') : '')).toUpperCase();
	}
</script>

{#snippet row(company: CompanyChoice)}
	{@const current = company.id === companyStore.current?.id}
	{@const busy = companyStore.switchingTo === company.id}
	<li>
		<button
			type="button"
			disabled={companyStore.switching}
			aria-current={current ? 'true' : undefined}
			onclick={() => void companyStore.choose(company.id)}
			class="flex w-full cursor-pointer items-center gap-3 rounded-lg border px-3 py-2.5 text-left transition outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-inset disabled:cursor-default disabled:opacity-60 {current
				? 'border-primary bg-primary/5'
				: 'border-border hover:bg-accent'}"
		>
			<span
				class="flex size-9 shrink-0 items-center justify-center rounded-md bg-primary/10 text-xs font-semibold text-primary"
				>{initials(company.name)}</span
			>
			<span class="flex min-w-0 flex-1 flex-col">
				<span class="truncate text-sm font-medium">{company.name}</span>
				{#if company.is_default}<span class="text-xs text-muted-foreground">Default company</span>{/if}
			</span>
			{#if busy}
				<span
					class="size-4 shrink-0 animate-spin rounded-full border-2 border-primary border-t-transparent"
					role="status"
					aria-label="Switching"
				></span>
			{:else if current}
				<span class="flex shrink-0 items-center gap-1 text-xs font-medium text-primary">
					<AppIcon name="check" class="size-4" /> Current
				</span>
			{/if}
		</button>
	</li>
{/snippet}

<Dialog.Root
	open={companyStore.modalOpen}
	onOpenChange={(open) => {
		if (!open) {
			query = '';
			companyStore.closeSwitcher();
		}
	}}
>
	<Dialog.Content class="pb-4">
		<Dialog.Header>
			<Dialog.Title>Switch company</Dialog.Title>
			<Dialog.Description>
				Pick the company to work in. Lists and new records follow your choice.
			</Dialog.Description>
		</Dialog.Header>

		{#if searchable}
			<input
				type="search"
				bind:value={query}
				placeholder="Search companies"
				aria-label="Search companies"
				class="h-9 w-full rounded-md border border-input bg-transparent px-3 text-sm outline-none focus-visible:ring-2 focus-visible:ring-ring"
			/>
		{/if}

		<ul class="max-h-80 space-y-2 overflow-y-auto" aria-label="Companies">
			{#each shown as company (company.id)}
				{@render row(company)}
			{:else}
				<li class="py-6 text-center text-sm text-muted-foreground">No company matches.</li>
			{/each}
		</ul>

		{#if companyStore.error}
			<p class="text-sm text-destructive" role="alert">{companyStore.error}</p>
		{/if}
	</Dialog.Content>
</Dialog.Root>
