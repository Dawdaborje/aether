<script lang="ts">
	import { createMutation, createQuery, useQueryClient } from '@tanstack/svelte-query';
	import {
		decideRequest,
		fetchSignUpAdmin,
		type SignUpRequest,
		type SignUpSettings
	} from '$lib/auth/signUp';
	import StartCards from '$lib/components/start/StartCards.svelte';
	import LoadFailed from '$lib/components/errors/LoadFailed.svelte';
	import ControlPanel from '$lib/components/layout/shell/ControlPanel.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { TableSkeleton } from '$lib/components/ui/skeleton';
	import { Switch } from '$lib/components/ui/switch';
	import { errorMessage, loadFailure } from '$lib/errors/report';
	import { updateSetting } from '$lib/settings/api';

	const KEY = ['platform', 'sign-up'];
	const client = useQueryClient();
	const query = createQuery(() => ({ queryKey: KEY, queryFn: fetchSignUpAdmin }));
	const failed = $derived(
		query.error ? loadFailure(query.error, 'The sign-up settings could not be loaded.') : null
	);
	const many = $derived(query.data?.many_organizations === true);

	let draft = $state<SignUpSettings | null>(null);
	$effect(() => {
		if (query.data && !draft) draft = $state.snapshot(query.data.settings);
	});
	const changed = $derived.by(() => {
		const [now, before] = [draft, query.data?.settings];
		if (!now || !before) return [];
		return (Object.keys(now) as (keyof SignUpSettings)[]).filter(
			(key) => JSON.stringify(now[key]) !== JSON.stringify(before[key])
		);
	});

	const save = createMutation(() => ({
		mutationFn: async () => {
			// Opening up comes last, so the rules are in place before anyone can come in; closing comes first.
			const keys = changed.filter((key) => key !== 'mode');
			const mode = changed.includes('mode') ? (['mode'] as const) : [];
			const order = draft!.mode === 'off' ? [...mode, ...keys] : [...keys, ...mode];
			for (const key of order)
				await updateSetting(
					many ? 'global' : 'organization',
					`auth.sign_up.${key}`,
					$state.snapshot(draft![key])
				);
		},
		onSettled: async (_, error) => {
			await client.invalidateQueries({ queryKey: KEY });
			// The server writes icons out again, so what is stored is what to go on from.
			if (!error && query.data) draft = $state.snapshot(query.data.settings);
		}
	}));
	const decide = createMutation(() => ({
		mutationFn: (input: { request: SignUpRequest; accept: boolean }) =>
			decideRequest(input.request.id, input.accept),
		onSettled: () => client.invalidateQueries({ queryKey: KEY })
	}));

	const MODES = [
		['off', 'Nobody', 'An administrator creates every account.'],
		['invited', 'Invited people', 'They need an invitation from you.'],
		['approval', 'Anyone, after approval', 'You accept or decline each request.'],
		['open', 'Anyone', 'The account works once the email is confirmed.']
	] as const;
</script>

<ControlPanel crumbs={[{ label: 'Sign-up' }]} />

{#snippet toggle(
	key: 'join' | 'business' | 'confirm_email' | 'limit',
	title: string,
	sub: string,
	locked = false
)}
	<div class="flex items-start justify-between gap-4 py-3">
		<div>
			<p id="sign-up-{key}" class="text-sm font-medium">{title}</p>
			<p id="sign-up-{key}-help" class="text-sm text-muted-foreground">{sub}</p>
		</div>
		{#if locked}
			<span class="shrink-0 text-sm text-muted-foreground">Not available</span>
		{:else if draft}
			<Switch
				bind:checked={draft[key]}
				aria-labelledby="sign-up-{key}"
				aria-describedby="sign-up-{key}-help"
			/>
		{/if}
	</div>
{/snippet}

<div class="w-full max-w-[760px] space-y-8 px-4 py-6 md:px-6">
	<header class="flex flex-wrap items-start justify-between gap-4">
		<div class="space-y-1">
			{#if many}<p class="text-sm text-muted-foreground">All organizations</p>{/if}
			<h1 class="text-2xl font-normal tracking-tight md:text-3xl">Sign-up</h1>
			<p class="text-sm text-muted-foreground">
				Who can create an account, on the web and in MyAether.
			</p>
		</div>
		{#if draft}
			<Button disabled={save.isPending || !changed.length} onclick={() => save.mutate()}>
				{save.isPending ? 'Saving…' : save.isSuccess && !changed.length ? 'Saved' : 'Save changes'}
			</Button>
		{/if}
	</header>

	{#if save.error || decide.error}
		<p class="text-sm text-destructive" role="alert">
			{errorMessage(save.error ?? decide.error, 'The change could not be saved.')}
		</p>
	{/if}

	{#if failed && !query.data}
		<LoadFailed message={failed} onRetry={() => void query.refetch()} retrying={query.isFetching} />
	{:else if !query.data || !draft}
		<TableSkeleton rows={4} columns={1} label="Loading the sign-up settings…" />
	{:else}
		{#if query.data.requests.length}
			<section class="space-y-2" aria-labelledby="sign-up-requests">
				<h2 id="sign-up-requests" class="text-sm font-semibold">
					Waiting for your answer ({query.data.requests.length})
				</h2>
				<ul class="divide-y divide-border rounded-md border border-border bg-card px-4">
					{#each query.data.requests as request (request.id)}
						<li class="flex flex-wrap items-center justify-between gap-3 py-3 text-sm">
							<div>
								<p class="font-medium">{request.name}</p>
								<p class="text-muted-foreground">
									{request.email}{request.confirmed ? '' : ' (not confirmed)'} · {new Date(
										request.asked_at
									).toLocaleString()}
								</p>
							</div>
							<div class="flex gap-2">
								<Button
									size="sm"
									variant="outline"
									disabled={decide.isPending}
									aria-label="Decline {request.name}"
									onclick={() => decide.mutate({ request, accept: false })}>Decline</Button
								>
								<Button
									size="sm"
									disabled={decide.isPending}
									aria-label="Accept {request.name}"
									onclick={() => decide.mutate({ request, accept: true })}>Accept</Button
								>
							</div>
						</li>
					{/each}
				</ul>
			</section>
		{/if}

		<fieldset class="space-y-2">
			<legend class="text-sm font-semibold">Who can create an account</legend>
			<div class="divide-y divide-border rounded-md border border-border bg-card px-4">
				{#each MODES as [value, title, sub] (value)}
					<label class="flex cursor-pointer items-start gap-3 py-3">
						<input type="radio" name="sign-up-mode" class="mt-1" {value} bind:group={draft.mode} />
						<span>
							<span class="block text-sm font-medium">{title}</span>
							<span class="block text-sm text-muted-foreground">{sub}</span>
						</span>
					</label>
				{/each}
			</div>
		</fieldset>

		{#if draft.mode !== 'off'}
			{#if !query.data.email_works}
				<p class="border-l-4 border-warning bg-field px-3 py-3 text-sm" role="status">
					This server cannot send email yet. Until that is set up,
					{draft.confirm_email
						? 'nobody can create an account, because the code cannot be sent.'
						: 'invitations must be passed on by hand and nobody hears about an answer.'}
				</p>
			{/if}
			<section class="space-y-2" aria-labelledby="sign-up-choices">
				<h2 id="sign-up-choices" class="text-sm font-semibold">What new people can choose</h2>
				<div class="divide-y divide-border rounded-md border border-border bg-card px-4">
					{#if draft.mode !== 'invited'}
						{@render toggle('join', 'Join with an invitation', 'The invitation sets the role.')}
					{/if}
					{@render toggle(
						'business',
						'Run a business',
						many
							? 'Creates a new organization. The person becomes its owner.'
							: 'Needs Aether Enterprise. Open source holds one organization.',
						!many
					)}
					{#if many && draft.business}
						<label class="flex items-center justify-between gap-4 py-3 text-sm">
							<span>How many businesses one person can own</span>
							<Input
								type="number"
								min={1}
								max={100}
								class="w-24"
								bind:value={draft.max_businesses}
							/>
						</label>
					{/if}
				</div>
			</section>
			<section class="space-y-2" aria-labelledby="sign-up-cards">
				<h2 id="sign-up-cards" class="text-sm font-semibold">The start screen</h2>
				<p class="text-sm text-muted-foreground">
					The cards people choose from, on the web and in MyAether. A card shows only while its
					switch above is on.
				</p>
				<StartCards bind:ways={draft.ways} apps={query.data.apps} {many} />
			</section>
			<section class="space-y-2" aria-labelledby="sign-up-safety">
				<h2 id="sign-up-safety" class="text-sm font-semibold">Safety</h2>
				<div class="divide-y divide-border rounded-md border border-border bg-card px-4">
					{@render toggle(
						'confirm_email',
						'Confirm the email address',
						draft.confirm_email
							? 'Sends a 6-digit code before the account works.'
							: "Off: anyone can make an account with someone else's address, and can find out which addresses have one."
					)}
					{@render toggle(
						'limit',
						'Limit repeated sign-ups',
						'Slows down many attempts from one address.'
					)}
				</div>
			</section>
		{/if}
	{/if}
</div>
