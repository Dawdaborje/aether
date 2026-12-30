<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { deskNav, navHref } from '$lib/components/layout/nav';
	import { iconRef } from '$lib/icons';
	import AppIcon from '$lib/icons/AppIcon.svelte';

	const descriptions: Record<string, string> = {
		'/desk/apps': 'Install, update and remove plugins.',
		'/desk/plugins': 'Turn plugins on or off for the organization, and uninstall them.',
		'/desk/plugin-activity': 'Installs, upgrades and removals, and who did them.',
		'/desk/bridges': 'Turn on the services Aether talks to: email, SMS, AI, sign-in.',
		'/desk/schedules': 'Recurring tasks, their runs and the job queue, per organization.',
		'/desk/mantle': 'The cache: what is kept in memory and how hot it is.',
		'/desk/health': 'Database, jobs and services at a glance.',
		'/desk/requests': 'Every request: how many, how fast, by whom, and what failed.',
		'/desk/studio': 'Build and inspect: models, schema, API.'
	};

	// Same tools, in the same order, as the desk's own navigation.
	const tools = deskNav.items;
</script>

<ControlPanel crumbs={[{ label: 'Desk' }]} />

<div class="flex w-full flex-1 flex-col gap-4 px-4 py-4 md:px-6">
	<ul class="grid grid-cols-[repeat(auto-fill,minmax(16rem,1fr))] gap-3">
		{#each tools as tool (tool.href ?? tool.label)}
			{@const Icon = iconRef(tool.icon)}
			<li>
				<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
				<a
					href={navHref(tool.href ?? '/desk')}
					class="flex h-full items-start gap-3 rounded-lg border border-border bg-card p-4 transition hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none"
				>
					<span
						class="flex size-9 shrink-0 items-center justify-center rounded-md bg-primary/10 text-primary"
					>
						{#if Icon}<AppIcon name={Icon} class="size-5" />{/if}
					</span>
					<span class="min-w-0">
						<span class="block text-sm font-medium">{tool.label}</span>
						{#if tool.href && descriptions[tool.href]}
							<span class="block text-xs text-muted-foreground">{descriptions[tool.href]}</span>
						{/if}
					</span>
				</a>
			</li>
		{/each}
	</ul>
</div>
