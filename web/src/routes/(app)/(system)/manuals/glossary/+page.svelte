<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Input } from '$lib/components/ui/input';
	import ManualBody from '$lib/manuals/ManualBody.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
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
	crumbs={[{ label: m.manuals_title(), href: '/manuals' }, { label: m.manuals_tab_glossary() }]}
/>

<header class="mb-8 border-b border-border pb-8">
	<h1 class="text-3xl font-semibold tracking-tight">{m.manuals_tab_glossary()}</h1>
	<p class="mt-2 text-muted-foreground">{m.manuals_glossary_intro()}</p>
	<label class="sr-only" for="glossary-filter">{m.manuals_glossary_filter()}</label>
	<div class="relative mt-6 max-w-xl">
		<AppIcon
			name="search"
			class="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
		/>
		<Input
			id="glossary-filter"
			type="search"
			bind:value={filter}
			placeholder={m.manuals_glossary_filter()}
			class="h-11 pl-9"
		/>
	</div>
</header>

{#if failed}
	<p class="text-sm text-destructive">{m.manuals_load_failed()}</p>
{:else if !terms}
	<p class="text-sm text-muted-foreground">{m.manuals_loading()}</p>
{:else if terms.length === 0}
	<p class="text-sm text-muted-foreground">{m.manuals_glossary_empty()}</p>
{:else}
	<nav aria-label={m.manuals_glossary_letters()} class="mb-8 flex flex-wrap gap-1.5">
		{#each byLetter as group (group.letter)}
			<a
				href="#letter-{group.letter}"
				class="grid size-8 place-items-center rounded-md border border-border text-sm font-medium hover:border-primary hover:text-primary"
				>{group.letter}</a
			>
		{/each}
	</nav>
	{#each byLetter as group (group.letter)}
		<section
			id="letter-{group.letter}"
			class="mb-10 grid scroll-mt-6 gap-4 border-t border-border pt-6 md:grid-cols-[3rem_1fr]"
		>
			<h2 class="text-3xl leading-none font-semibold text-primary">{group.letter}</h2>
			<dl class="grid gap-4 lg:grid-cols-2 2xl:grid-cols-3">
				{#each group.terms as term (`${term.plugin}/${term.id}`)}
					<div
						id="{term.plugin}-{term.id}"
						class="flex scroll-mt-6 flex-col rounded-lg border border-border bg-card p-4 target:border-primary"
					>
						<dt class="mb-2 flex items-start justify-between gap-3">
							<span class="font-semibold">{term.term}</span>
							<span
								class="shrink-0 rounded-full bg-muted px-2 py-0.5 text-xs font-medium text-muted-foreground"
								>{term.app}</span
							>
						</dt>
						<dd class="flex flex-1 flex-col text-sm text-muted-foreground">
							<ManualBody html={term.definition_html} termHref={(id) => `#${term.plugin}-${id}`} />
							{#if term.see.length > 0 || term.manual}
								<div
									class="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border pt-3 text-xs"
								>
									{#if term.see.length > 0}
										<p>
											{m.manuals_glossary_see()}:
											{#each term.see as id, index (id)}
												{index > 0 ? ', ' : ''}<a
													href="#{term.plugin}-{id}"
													class="text-primary hover:underline">{nameOf(term.plugin, id)}</a
												>
											{/each}
										</p>
									{:else}
										<span></span>
									{/if}
									{#if term.manual}
										<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
										<a
											href={navHref(manualPath(term.plugin, term.manual))}
											class="inline-flex items-center gap-1 font-medium text-primary hover:underline"
											>{m.manuals_glossary_read_more()}<AppIcon
												name="arrow-right"
												class="size-3"
											/></a
										>
									{/if}
								</div>
							{/if}
						</dd>
					</div>
				{/each}
			</dl>
		</section>
	{/each}
{/if}
