<script lang="ts">
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import AppIcon from '$lib/icons/AppIcon.svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { authSession } from '$lib/auth/session.svelte';
	import { landingPath } from '$lib/auth/landing';
	import { onMount } from 'svelte';

	// Super users get every tool; a developer those that look inside their own organization.
	onMount(() => {
		if (!authSession.isDeveloper) {
			void goto(resolve(landingPath(authSession.me?.user)));
		}
	});

	type Tool = { name: string; description: string; href: string; icon: string };
	const allGroups: { title: string; superUser?: boolean; tools: Tool[] }[] = [
		{
			title: 'Build',
			superUser: true,
			tools: [
				{
					name: 'Models',
					description:
						'Define the records of each plugin: fields, types and rules. Renaming a field keeps its data.',
					href: '/desk/studio/models',
					icon: 'layers'
				},
				{
					name: 'Demo data',
					description:
						'Generate sample records for the models a plugin opts in with demo_model: pick a plugin, a model and how many.',
					href: '/desk/studio/demo',
					icon: 'sparkles'
				}
			]
		},
		{
			title: 'Inspect',
			tools: [
				{
					name: 'Schema',
					description:
						'Every migration of the database (applied, pending or changed) and its tables.',
					href: '/desk/studio/schema',
					icon: 'database'
				},
				{
					name: 'API explorer',
					description:
						'Call an installed plugin’s functions with a JSON payload and see the answer, status and time.',
					href: '/desk/studio/api',
					icon: 'send'
				}
			]
		}
	];
	const groups = $derived(allGroups.filter((group) => !group.superUser || authSession.isSuperUser));
</script>

{#if authSession.isDeveloper}
	<ControlPanel crumbs={[{ label: 'Developer tools' }]} />
	<div class="w-full max-w-6xl space-y-8 px-4 py-6 md:px-6">
		<header class="space-y-1">
			<h1 class="text-2xl font-normal tracking-tight md:text-3xl">Developer tools</h1>
			<p class="text-sm text-muted-foreground">
				{authSession.isSuperUser
					? 'Build plugins and look inside the running system.'
					: 'Look inside the organization you are a developer of.'}
			</p>
		</header>

		{#each groups as group (group.title)}
			<section class="space-y-3" aria-labelledby="studio-{group.title}">
				<h2 id="studio-{group.title}" class="text-sm font-semibold">{group.title}</h2>
				<!-- Carbon clickable tiles: flat on the layer, a hover shade, an arrow at the bottom. -->
				<ul class="grid gap-px sm:grid-cols-2 xl:grid-cols-4">
					{#each group.tools as tool (tool.href)}
						<li>
							<a
								href={resolve(tool.href as '/')}
								class="group flex h-full min-h-44 flex-col gap-3 bg-card p-4 transition-colors hover:bg-layer-hover focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-ring"
							>
								<AppIcon name={tool.icon} class="size-6 text-primary" />
								<span class="text-base">{tool.name}</span>
								<span class="text-sm text-muted-foreground">{tool.description}</span>
								<AppIcon
									name="arrow-right"
									class="mt-auto size-5 self-end text-primary transition-transform group-hover:translate-x-0.5"
								/>
							</a>
						</li>
					{/each}
				</ul>
			</section>
		{/each}
	</div>
{/if}
