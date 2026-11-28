<script lang="ts">
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import { Skeleton } from '$lib/components/ui/skeleton';
	import { loadFailure, reportError } from '$lib/errors/report';
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import {
		fetchRecordGrants,
		setRecordGrants,
		type RecordGrant,
		type RecordGrantModel
	} from '$lib/org/api';

	let {
		db,
		roleName,
		editable
	}: {
		db: string;
		roleName: string;
		/** A custom role, and the person may change what roles open (roles.manage and org.settings). */
		editable: boolean;
	} = $props();

	const client = useQueryClient();
	const key = $derived(['org', db, 'roles', roleName, 'grants']);
	const query = createQuery(() => ({
		queryKey: key,
		queryFn: () => fetchRecordGrants(db, roleName)
	}));
	const models = $derived<RecordGrantModel[] | null>(
		query.isError ? [] : (query.data?.models ?? null)
	);
	const grants = $derived<RecordGrant[]>(query.data?.grants ?? []);
	const failed = $derived(
		query.error ? loadFailure(query.error, 'Record access could not be loaded.') : null
	);
	const load = async () => {
		await query.refetch();
	};
	const save = createMutation(() => ({
		mutationFn: (next: RecordGrant[]) => setRecordGrants(db, roleName, next),
		onSuccess: (_result, next) =>
			client.setQueryData(key, (old: typeof query.data) => old && { ...old, grants: next }),
		onError: () => client.invalidateQueries({ queryKey: key })
	}));
	let saving = $state(false);

	const opLabel = { read: 'View', create: 'Create', write: 'Edit', delete: 'Delete' } as const;

	function has(model: string, op: string): boolean {
		return grants.find((g) => g.model === model)?.operations.includes(op) ?? false;
	}

	async function toggle(model: string, op: string, on: boolean) {
		if (saving) return;
		const others = grants.filter((g) => g.model !== model);
		const current = grants.find((g) => g.model === model)?.operations ?? [];
		const operations = on ? [...new Set([...current, op])] : current.filter((o) => o !== op);
		const next = operations.length ? [...others, { model, operations }] : others;
		saving = true;
		try {
			await save.mutateAsync(next);
		} catch (error) {
			reportError(error, 'Record access could not be saved.');
		} finally {
			saving = false;
		}
	}

	const byPlugin = $derived.by(() => {
		const groups = new Map<string, { label: string; models: RecordGrantModel[] }>();
		for (const item of models ?? []) {
			const group = groups.get(item.plugin) ?? { label: item.plugin_label, models: [] };
			group.models.push(item);
			groups.set(item.plugin, group);
		}
		return [...groups.entries()].map(([key, group]) => ({ key, ...group }));
	});
</script>

<section class="space-y-3">
	<h2 class="text-base font-medium tracking-tight">Record access</h2>
	{#if models === null}
		<Skeleton class="h-24 w-full rounded-md" />
	{:else if failed}
		<LoadFailed message={failed} onRetry={load} />
	{:else if byPlugin.length === 0}
		<p class="text-sm text-muted-foreground">
			No installed plugin restricts who may see or change its records, so there is nothing to open
			for this role.
		</p>
	{:else}
		<p class="text-sm text-muted-foreground">
			{#if editable}
				Open records that a plugin keeps restricted to this role. This only adds access: what a
				plugin's own rules already give, and the limits they put on records (such as “only while
				pending”), still apply.
			{:else}
				Records this role has been opened up to, on top of what the plugins' rules give it.
			{/if}
		</p>
		{#each byPlugin as plugin (plugin.key)}
			<div class="rounded-lg border border-border">
				<h3 class="border-b border-border px-4 py-2 text-sm font-medium">{plugin.label}</h3>
				<ul class="divide-y divide-border">
					{#each plugin.models as item (item.model)}
						<li class="flex flex-wrap items-center gap-x-4 gap-y-1 px-4 py-2.5">
							<span class="min-w-40 text-sm font-medium">{item.model_label}</span>
							{#each item.operations as op (op)}
								<label class="flex items-center gap-1.5 text-sm">
									<Checkbox
										checked={has(item.model, op)}
										disabled={!editable || saving}
										aria-label={`${opLabel[op]} ${item.model_label}`}
										onCheckedChange={(on) => toggle(item.model, op, on === true)}
									/>
									{opLabel[op]}
								</label>
							{/each}
						</li>
					{/each}
				</ul>
			</div>
		{/each}
	{/if}
</section>
