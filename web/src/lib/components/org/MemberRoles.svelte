<script lang="ts">
	import { Badge } from '$lib/components/ui/badge';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { NativeSelect, NativeSelectOption } from '$lib/components/ui/native-select';
	import { Switch } from '$lib/components/ui/switch';
	import type { OrgRole } from '$lib/org/api';
	import { humanizeRoleName, kindLabel, matchesSearch, roleKind } from './roleDisplay';

	let {
		catalog = [],
		assigned = [],
		canManageAdmin = false,
		working = false,
		onGrant,
		onRevoke
	}: {
		/** Every role of the organization. */
		catalog?: OrgRole[];
		/** Role names this member holds. */
		assigned?: string[];
		canManageAdmin?: boolean;
		working?: boolean;
		onGrant: (name: string) => void | Promise<void>;
		onRevoke: (name: string) => void | Promise<void>;
	} = $props();

	let query = $state('');
	/** Which roles to list: every one, those the member holds, or those they do not. */
	let show = $state<'all' | 'assigned' | 'unassigned'>('all');
	/** A workspace group key (see `groupOf`), or `all`. */
	let workspace = $state('all');
	const showOptions = [
		['all', 'All'],
		['assigned', 'Assigned'],
		['unassigned', 'Unassigned']
	] as const;

	type Plugin = { key: string; label: string; roles: OrgRole[]; held: number };
	type Group = { key: string; label: string; plugins: Plugin[]; held: number; total: number };

	/** Held roles the catalog no longer lists (a removed plugin) still show, so they can be revoked. */
	const all = $derived([
		...catalog,
		...assigned
			.filter((name) => !catalog.some((role) => role.name === name))
			.map((name): OrgRole => ({
				name,
				label: humanizeRoleName(name),
				description: 'This role is no longer defined by any installed plugin.',
				is_system: false,
				holders: [],
				plugin: name.includes('.') ? name.split('.')[0] : null
			}))
	]);

	function groupOf(role: OrgRole): { key: string; label: string } {
		const kind = roleKind(role.name, role.is_system);
		if (kind === 'custom') return { key: '~custom', label: 'Custom roles' };
		if (role.workspace)
			return { key: role.workspace, label: role.workspace_label || role.workspace };
		if (kind === 'system') return { key: '~organization', label: 'Organization' };
		return { key: '~other', label: 'Other' };
	}

	function pluginOf(role: OrgRole): { key: string; label: string } {
		if (role.plugin) return { key: role.plugin, label: role.plugin_label || role.plugin };
		const kind = roleKind(role.name, role.is_system);
		return kind === 'custom'
			? { key: '~custom', label: 'Defined in this organization' }
			: { key: '~core', label: 'Access and administration' };
	}

	/** The workspaces roles belong to, for the filter. */
	const workspaceOptions = $derived.by(() => {
		const found = new Map<string, { key: string; label: string; held: number; total: number }>();
		for (const role of all) {
			const g = groupOf(role);
			const entry = found.get(g.key) ?? { ...g, held: 0, total: 0 };
			entry.total += 1;
			if (assigned.includes(role.name)) entry.held += 1;
			found.set(g.key, entry);
		}
		return [...found.values()].sort((a, b) => {
			const rank = (key: string) => (key === '~organization' ? 0 : key.startsWith('~') ? 2 : 1);
			return rank(a.key) - rank(b.key) || a.label.localeCompare(b.label);
		});
	});

	const groups = $derived.by((): Group[] => {
		const needle = query.trim();
		const byGroup = new Map<string, { label: string; plugins: Map<string, Plugin> }>();
		for (const role of all) {
			const isHeld = assigned.includes(role.name);
			if (show === 'assigned' && !isHeld) continue;
			if (show === 'unassigned' && isHeld) continue;
			const g = groupOf(role);
			if (workspace !== 'all' && g.key !== workspace) continue;
			const p = pluginOf(role);
			if (
				needle &&
				!matchesSearch(
					[
						role.name,
						role.label,
						role.description,
						p.label,
						g.label,
						kindLabel(roleKind(role.name, role.is_system))
					],
					needle
				)
			)
				continue;
			const group = byGroup.get(g.key) ?? { label: g.label, plugins: new Map() };
			const plugin = group.plugins.get(p.key) ?? { key: p.key, label: p.label, roles: [], held: 0 };
			plugin.roles.push(role);
			if (isHeld) plugin.held += 1;
			group.plugins.set(p.key, plugin);
			byGroup.set(g.key, group);
		}
		return [...byGroup.entries()]
			.map(([key, group]) => {
				const plugins = [...group.plugins.values()].sort((a, b) => a.label.localeCompare(b.label));
				for (const plugin of plugins) plugin.roles.sort((a, b) => a.label.localeCompare(b.label));
				return {
					key,
					label: group.label,
					plugins,
					held: plugins.reduce((sum, plugin) => sum + plugin.held, 0),
					total: plugins.reduce((sum, plugin) => sum + plugin.roles.length, 0)
				};
			})
			.sort((a, b) => {
				// Organization first, custom last, the rest by name.
				const rank = (key: string) => (key === '~organization' ? 0 : key.startsWith('~') ? 2 : 1);
				return rank(a.key) - rank(b.key) || a.label.localeCompare(b.label);
			});
	});

	const shown = $derived(groups.reduce((sum, group) => sum + group.total, 0));
	const filtering = $derived(query.trim() !== '' || show !== 'all' || workspace !== 'all');

	function locked(role: OrgRole): boolean {
		return role.name === 'org_admin' && !canManageAdmin;
	}

	/** What the member holds, sorted by name, so it reads at a glance. */
	const heldRoles = $derived(
		all
			.filter((role) => assigned.includes(role.name))
			.sort((a, b) => a.label.localeCompare(b.label))
	);
</script>

<div class="space-y-5">
	<section class="space-y-2" aria-label="Assigned roles">
		<h3 class="text-sm font-semibold">Assigned roles</h3>
		{#if heldRoles.length === 0}
			<p class="text-sm text-muted-foreground">No roles yet. Switch one on below to grant it.</p>
		{:else}
			<ul class="flex flex-wrap gap-2">
				{#each heldRoles as role (role.name)}
					<li
						class="inline-flex items-center gap-1 rounded-chip bg-muted py-0.5 pr-1 pl-3 text-sm"
						title={role.description || role.name}
					>
						{role.label}
						<button
							type="button"
							class="inline-flex size-6 items-center justify-center rounded-chip text-muted-foreground hover:bg-layer-hover hover:text-foreground disabled:pointer-events-none disabled:opacity-50"
							aria-label={`Revoke ${role.label}`}
							title={locked(role) ? 'Only an admin can change this role' : `Revoke ${role.label}`}
							disabled={working || locked(role)}
							onclick={() => void onRevoke(role.name)}
						>
							<span aria-hidden="true">×</span>
						</button>
					</li>
				{/each}
			</ul>
		{/if}
	</section>

	<div
		class="gap-6 border-t border-border pt-5 {workspaceOptions.length > 1
			? 'md:grid md:grid-cols-[14rem_minmax(0,1fr)]'
			: ''}"
	>
		{#if workspaceOptions.length > 1}
			<!-- One entry per workspace (workspace.toml); the select below stands in on small screens. -->
			<nav aria-label="Workspaces" class="hidden self-start md:sticky md:top-0 md:block">
				<ul class="space-y-px">
					{#each [{ key: 'all', label: 'All workspaces', held: assigned.length, total: all.length }, ...workspaceOptions] as option (option.key)}
						<li>
							<button
								type="button"
								class="flex w-full items-center gap-2 border-l-2 px-3 py-2 text-left text-sm hover:bg-layer-hover {workspace ===
								option.key
									? 'border-primary bg-muted font-semibold text-foreground'
									: 'border-transparent text-muted-foreground'}"
								aria-current={workspace === option.key ? 'true' : undefined}
								onclick={() => (workspace = option.key)}
							>
								<span class="min-w-0 flex-1 truncate">{option.label}</span>
								<span class="text-xs text-muted-foreground tabular-nums">
									{option.held}/{option.total}
								</span>
							</button>
						</li>
					{/each}
				</ul>
			</nav>
		{/if}
		<div class="min-w-0 space-y-5">
			<div class="flex flex-wrap items-center gap-3">
				<Input
					type="search"
					placeholder="Search roles"
					aria-label="Search roles"
					class="max-w-xs"
					bind:value={query}
				/>
				{#if workspaceOptions.length > 1}
					<NativeSelect
						class="w-52 md:hidden"
						aria-label="Workspace"
						value={workspace}
						onchange={(event) => (workspace = event.currentTarget.value)}
					>
						<NativeSelectOption value="all">All workspaces</NativeSelectOption>
						{#each workspaceOptions as option (option.key)}
							<NativeSelectOption value={option.key}>{option.label}</NativeSelectOption>
						{/each}
					</NativeSelect>
				{/if}
				<div class="flex items-center gap-1.5" role="group" aria-label="Show roles">
					{#each showOptions as [id, label] (id)}
						<Button
							size="xs"
							variant={show === id ? 'default' : 'outline'}
							aria-pressed={show === id}
							onclick={() => (show = id)}
						>
							{label}
						</Button>
					{/each}
				</div>
				<p class="ml-auto text-sm text-muted-foreground" aria-live="polite">
					{assigned.length} assigned{filtering ? ` · ${shown} shown` : ` of ${all.length}`}
				</p>
			</div>

			{#each groups as group (group.key)}
				<section class="space-y-2">
					<h3 class="flex items-baseline gap-2 text-sm font-semibold">
						{group.label}
						<span class="font-normal text-muted-foreground">{group.held} of {group.total}</span>
					</h3>
					<div class="space-y-2">
						{#each group.plugins as plugin (plugin.key)}
							<details
								class="group rounded-card bg-card"
								open={plugin.held > 0 ||
									query.trim() !== '' ||
									workspace !== 'all' ||
									show === 'unassigned' ||
									group.plugins.length === 1}
							>
								<summary
									class="flex cursor-pointer list-none items-center gap-3 px-4 py-3 text-sm select-none hover:bg-layer-hover"
								>
									<span
										class="text-muted-foreground transition-transform group-open:rotate-90"
										aria-hidden="true">›</span
									>
									<span class="font-medium">{plugin.label}</span>
									<span class="ml-auto flex items-center gap-2">
										{#if plugin.held > 0}
											<Badge variant="secondary">{plugin.held} of {plugin.roles.length}</Badge>
										{:else}
											<span class="text-xs text-muted-foreground"
												>{plugin.roles.length} available</span
											>
										{/if}
									</span>
								</summary>
								<ul class="divide-y divide-border border-t border-border">
									{#each plugin.roles as role (role.name)}
										{@const held = assigned.includes(role.name)}
										<!-- The whole row is the switch's label, so clicking anywhere on it toggles. -->
										<li>
											<label
												class="flex items-start gap-3 px-4 py-3 hover:bg-layer-hover"
												class:cursor-pointer={!(working || locked(role))}
											>
												<span class="min-w-0 flex-1">
													<span class="block text-sm" class:font-semibold={held}>
														{role.label}
													</span>
													{#if role.description}
														<span class="block text-xs text-muted-foreground"
															>{role.description}</span
														>
													{/if}
													<span class="block font-mono text-xs text-muted-foreground/70"
														>{role.name}</span
													>
													{#if locked(role)}
														<span class="block text-xs text-muted-foreground">
															Only an organization admin can change this role.
														</span>
													{/if}
												</span>
												<Switch
													size="sm"
													aria-label={`${held ? 'Revoke' : 'Grant'} ${role.label}`}
													title={locked(role) ? 'Only an admin can change this role' : undefined}
													bind:checked={
														() => held,
														(checked) => void (checked ? onGrant(role.name) : onRevoke(role.name))
													}
													disabled={working || locked(role)}
												/>
											</label>
										</li>
									{/each}
								</ul>
							</details>
						{/each}
					</div>
				</section>
			{:else}
				<p class="text-sm text-muted-foreground">
					{filtering ? 'No role matches.' : 'This organization has no roles yet.'}
				</p>
			{/each}
		</div>
	</div>
</div>
