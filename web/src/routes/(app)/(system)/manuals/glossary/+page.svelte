<script lang="ts">
	import { resolve } from '$app/paths';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Input } from '$lib/components/ui/input';
	import ManualBody from '$lib/manuals/ManualBody.svelte';
	import { glossary, manualPath, type GlossaryTerm } from '$lib/manuals/api';
	import { navHref } from '$lib/components/layout/nav';
	import { m } from '$lib/paraglide/messages';
	import { createQuery } from '@tanstack/svelte-query';

	const glossaryQuery = createQuery(() => ({
		queryKey: ['manuals', 'glossary'],
		queryFn: () => glossary()
	}));
	const terms = $derived<GlossaryTerm[] | null>(glossaryQuery.data?.terms ?? null);
	const failed = $derived(glossaryQuery.isError);
	let filter = $state('');

	const letterOf = (term: string) => {
		const first = term.normalize('NFD').charAt(0).toUpperCase();
		return /[A-Z]/.test(first) ? first : '#';
	};

	const shown = $derived.by(() => {
		const needle = filter.trim().toLowerCase();
		return (terms ?? []).filter(
			(t) => !needle || [t.term, ...t.aliases].some((w) => w.toLowerCase().includes(needle))
		);
	});

	const byLetter = $derived.by(() => {
		const out: { letter: string; terms: GlossaryTerm[] }[] = [];
		for (const term of shown) {
			const letter = letterOf(term.term);
			const group = out.find((g) => g.letter === letter);
			if (group) group.terms.push(term);
			else out.push({ letter, terms: [term] });
		}
		return out;
	});

	const nameOf = (plugin: string, id: string) =>
		terms?.find((t) => t.plugin === plugin && t.id === id)?.term ?? id;
</script>

<ControlPanel
	crumbs={[
		{ label: m.manuals_title(), href: resolve('/manuals') },
		{ label: m.manuals_tab_glossary() }
	]}
/>

<label class="sr-only" for="glossary-filter">{m.manuals_glossary_filter()}</label>
<Input
	id="glossary-filter"
	type="search"
	bind:value={filter}
	placeholder={m.manuals_glossary_filter()}
	class="mb-4"
/>

{#if failed}
	<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
{:else if !terms}
	<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
{:else if terms.length === 0}
	<p class="text-sm text-muted-foreground">{m.manuals_glossary_empty()}</p>
{:else}
	<nav aria-label={m.manuals_glossary_letters()} class="mb-4 flex flex-wrap gap-1 text-sm">
		{#each byLetter as group (group.letter)}
			<a href="#letter-{group.letter}" class="rounded px-2 py-0.5 hover:bg-accent">{group.letter}</a
			>
		{/each}
	</nav>
	{#each byLetter as group (group.letter)}
		<section id="letter-{group.letter}" class="mb-6">
			<h2 class="mb-2 border-b border-border text-sm font-semibold">{group.letter}</h2>
			<dl class="space-y-4">
				{#each group.terms as term (`${term.plugin}/${term.id}`)}
					<div id="{term.plugin}-{term.id}">
						<dt class="flex items-baseline gap-2">
							<span class="font-medium">{term.term}</span>
							<span class="text-xs text-muted-foreground">{term.app}</span>
						</dt>
						<dd class="text-sm">
							<ManualBody html={term.definition_html} termHref={(id) => `#${term.plugin}-${id}`} />
							{#if term.see.length > 0}
								<p class="text-xs text-muted-foreground">
									{m.manuals_glossary_see()}:
									{#each term.see as id, index (id)}
										{index > 0 ? ', ' : ''}<a
											href="#{term.plugin}-{id}"
											class="text-primary hover:underline">{nameOf(term.plugin, id)}</a
										>
									{/each}
								</p>
							{/if}
							{#if term.manual}
								<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
								<a
									href={navHref(manualPath(term.plugin, term.manual))}
									class="text-xs font-medium text-primary hover:underline"
									>{m.manuals_glossary_read_more()}</a
								>
							{/if}
						</dd>
					</div>
				{/each}
			</dl>
		</section>
	{/each}
{/if}
