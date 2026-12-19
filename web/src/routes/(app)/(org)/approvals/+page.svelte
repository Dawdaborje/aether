<script lang="ts">
	import { approvalsApi, type ApprovalRequest } from '$lib/approvals/api';
	import { onApprovals } from '$lib/approvals/approvalsStore.svelte';
	import ApprovalActions from '$lib/approvals/ApprovalActions.svelte';
	import StateBadge from '$lib/approvals/StateBadge.svelte';
	import { formatDateTime } from '$lib/approvals/when';
	import { navHref } from '$lib/components/layout/nav';
	import { titleCrumb } from '$lib/components/layout/pageTrail.svelte';
	import { Empty } from '$lib/components/ui/empty';
	import * as Tabs from '$lib/components/ui/tabs';
	import { timeAgo } from '$lib/notifications/time';
	import { m } from '$lib/paraglide/messages';

	let tab = $state('waiting');
	let requests = $state<ApprovalRequest[] | null>(null);
	let failure = $state<string | null>(null);

	let latest = 0;
	async function load(mine: boolean): Promise<void> {
		const current = ++latest;
		const answer = await approvalsApi.list(mine);
		if (current !== latest) return;
		failure = answer.ok ? null : (answer.error ?? m.approvals_load_failed());
		if (answer.data) requests = answer.data.requests;
	}

	$effect(() => {
		const mine = tab === 'mine';
		requests = null;
		void load(mine);
		return onApprovals(() => void load(mine));
	});

	titleCrumb(m.approvals_title());
</script>

{#snippet list(empty: string)}
	{#if failure}
		<p class="py-4 text-sm text-destructive" role="alert">{failure}</p>
	{:else if requests?.length === 0}
		<Empty icon="user-check" title={empty} />
	{:else}
		<ul class="divide-y rounded-lg border bg-card" aria-busy={requests === null}>
			{#each requests ?? [] as request (request.id)}
				{@const name = request.title ?? request.record}
				<li class="space-y-2 px-4 py-3" data-testid="approval-row">
					<div class="flex flex-wrap items-center gap-2">
						{#if request.link}
							<!-- eslint-disable-next-line svelte/no-navigation-without-resolve -- navHref() applies the base path -->
							<a href={navHref(request.link)} class="font-medium text-primary hover:underline"
								>{name}</a
							>
						{:else}
							<span class="font-medium">{name}</span>
						{/if}
						<span class="text-sm text-muted-foreground">{request.label} · {request.plugin}</span>
						{#if tab === 'mine'}<StateBadge state={request.state} />{/if}
					</div>
					<p class="text-sm text-muted-foreground">
						{m.approvals_asked_by({
							name: request.requester.name,
							when: timeAgo(request.created_at)
						})}
						{#if request.state === 'open' && request.steps[request.step]}
							· {m.approvals_step({
								number: request.step + 1,
								total: request.steps.length,
								name: request.steps[request.step].name
							})} ({timeAgo(request.step_started)})
							{#if request.deadline}· {m.approvals_due({
									when: formatDateTime(request.deadline)
								})}{/if}
						{/if}
					</p>
					{#if request.reason}<p class="text-sm whitespace-pre-wrap">{request.reason}</p>{/if}
					<ApprovalActions {request} onchange={() => void load(tab === 'mine')} />
				</li>
			{/each}
		</ul>
	{/if}
{/snippet}

<div class="mx-auto w-full max-w-4xl space-y-6 p-6 md:p-10">
	<h1 class="text-2xl font-semibold tracking-tight">{m.approvals_title()}</h1>
	<Tabs.Root bind:value={tab}>
		<Tabs.List>
			<Tabs.Trigger value="waiting">{m.approvals_waiting_tab()}</Tabs.Trigger>
			<Tabs.Trigger value="mine">{m.approvals_mine_tab()}</Tabs.Trigger>
		</Tabs.List>
		<Tabs.Content value="waiting">{@render list(m.approvals_waiting_empty())}</Tabs.Content>
		<Tabs.Content value="mine">{@render list(m.approvals_mine_empty())}</Tabs.Content>
	</Tabs.Root>
</div>
