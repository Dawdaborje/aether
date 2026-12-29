<script lang="ts">
	import { tabName } from '$lib/components/layout/pageTrail.svelte';
	import { onMount } from 'svelte';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { resolve } from '$app/paths';
	import { fetchMe } from '$lib/auth/api';
	import { gotoLanding, gotoLogin } from '$lib/auth/landing';
	import { announceSessionChanged, authSession } from '$lib/auth/session.svelte';
	import {
		fetchStart,
		fetchSteps,
		inviteCode,
		joinWith,
		startOrganization,
		type Invitation,
		type StartCard
	} from '$lib/auth/signUp';
	import {
		complete,
		firstAnswers,
		follow,
		type Answers,
		type StartFlow
	} from '$lib/auth/startSteps';
	import { post } from '$lib/auth/mfa';
	import { confirmAction } from '$lib/components/dialogs/confirm.svelte';
	import AuthFrame from '$lib/components/auth/AuthFrame.svelte';
	import StepFields from '$lib/components/start/StepFields.svelte';
	import SvgIcon from '$lib/components/start/SvgIcon.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Input } from '$lib/components/ui/input';
	import { Label } from '$lib/components/ui/label';

	const client = useQueryClient();
	let step = $state<'checking' | 'why' | 'join' | 'steps'>('checking');
	let ways = $state<StartCard[]>([]);
	let invitations = $state<Invitation[]>([]);
	let code = $state('');
	let error = $state('');
	let working = $state(false);

	let way = $state<StartCard | null>(null);
	let flow = $state.raw<StartFlow>({ submit: '', steps: [] });
	let answers = $state.raw<Answers>({});
	let at = $state(0);
	const asking = $derived(follow(flow.steps, answers));
	const current = $derived(asking.steps[at]);
	const last = $derived(at >= asking.steps.length - 1);

	onMount(async () => {
		code = inviteCode(location.hash);
		try {
			if (!(await fetchMe())) {
				await gotoLogin(`/start${location.hash}`);
				return;
			}
			({ ways, invitations } = await fetchStart());
			step =
				code || invitations.length || (ways.length === 1 && ways[0].to === 'join') ? 'join' : 'why';
		} catch (err) {
			error = err instanceof Error ? err.message : 'This page could not be loaded.';
			step = 'why';
		}
	});

	async function attempt(work: () => Promise<void>) {
		if (working) return;
		working = true;
		error = '';
		try {
			await work();
		} catch (err) {
			error = err instanceof Error ? err.message : 'Something went wrong. Try again.';
		} finally {
			working = false;
		}
	}

	/** The person is in an organization now: everything read before is out of date. */
	async function entered(organization: string) {
		// Someone who was in another one goes on in the new one. Where the address decides, this changes nothing.
		const before = (await fetchMe())?.session.org_database_id;
		if (before && before !== organization) await post('/api/auth/org', { org: organization });
		await client.invalidateQueries();
		announceSessionChanged(true);
		await gotoLanding((await fetchMe())?.user, { replaceState: true });
	}

	const accept = (by: { code: string } | { invitation: string }) =>
		attempt(async () => {
			await entered((await joinWith(by)).organization);
		});

	const open = (card: StartCard) =>
		attempt(async () => {
			if (card.to === 'join') {
				step = 'join';
				return;
			}
			if (way?.id !== card.id) {
				flow = await fetchSteps(card.id);
				answers = firstAnswers(flow.steps);
				way = card;
			}
			at = 0;
			step = 'steps';
		});

	const create = () =>
		attempt(async () => {
			const made = await startOrganization(way!.id, asking.given);
			if (made.apps_failed)
				await confirmAction({
					title: 'Almost everything is ready',
					description:
						'Not every app could be added or set up. Ask an administrator of this server about it.',
					confirmLabel: 'Continue'
				});
			await entered(made.organization);
		});

	async function leave() {
		await authSession.signOut().catch(() => {});
		location.assign(resolve('/login'));
	}

	const back = () => {
		error = '';
		if (step === 'steps' && at > 0) at -= 1;
		else step = 'why';
	};

	tabName(() => 'Get started');
</script>

{#snippet problem()}
	{#if error}<p class="text-sm text-destructive" role="alert">{error}</p>{/if}
{/snippet}

{#snippet heading(title: string, sub: string)}
	<div class="space-y-2">
		<h1 class="text-2xl font-semibold">{title}</h1>
		<p class="text-sm text-muted-foreground">{sub}</p>
	</div>
{/snippet}

{#snippet card(way: StartCard)}
	<button
		type="button"
		class="flex w-full items-center gap-4 rounded-lg border border-border bg-card p-4 text-left transition outline-none hover:bg-accent focus-visible:ring-2 focus-visible:ring-ring"
		disabled={working}
		onclick={() => open(way)}
	>
		{#if way.icon}<SvgIcon svg={way.icon} />{/if}
		<span>
			<span class="block font-medium">{way.label}</span>
			<span class="block text-sm text-muted-foreground">{way.words}</span>
		</span>
	</button>
{/snippet}

{#if step === 'checking'}
	<div class="min-h-screen w-full bg-background" aria-busy="true"></div>
{:else}
	<AuthFrame>
		{#if step === 'why'}
			{#if ways.length}
				{@render heading('What would you like to do first?', 'You can add the others later.')}
				<div class="space-y-3">
					{#each ways as way (way.id)}{@render card(way)}{/each}
				</div>
			{:else}
				{@render heading(
					'You are not in an organization yet',
					'Ask an administrator to add you, then sign in again.'
				)}
			{/if}
			{@render problem()}
		{:else if step === 'join'}
			{@render heading(
				'Join a business',
				'The invitation decides if you join as staff or as a client.'
			)}
			{#each invitations as invitation (invitation.id)}
				<div class="space-y-3 rounded-lg border border-border bg-card p-4">
					<div>
						<p class="font-medium">{invitation.organization}</p>
						<p class="text-sm text-muted-foreground">
							{invitation.role_label ? `Invited you as ${invitation.role_label}` : 'Invited you'}
						</p>
					</div>
					<Button
						class="w-full"
						disabled={working}
						onclick={() => accept({ invitation: invitation.id })}>Accept</Button
					>
				</div>
			{/each}
			<form
				class="space-y-3"
				onsubmit={(event) => {
					event.preventDefault();
					void accept({ code });
				}}
			>
				<Label for="start-code">Have a code?</Label>
				<div class="flex gap-2">
					<Input
						id="start-code"
						bind:value={code}
						autocomplete="off"
						autocapitalize="characters"
						placeholder="ABCD-2345"
						required
					/>
					<Button type="submit" disabled={working || !code.trim()}>Join</Button>
				</div>
			</form>
			{@render problem()}
		{:else if current}
			{#key current.id}
				<form
					class="space-y-5"
					onsubmit={(event) => {
						event.preventDefault();
						if (last) void create();
						else at += 1;
					}}
				>
					{@render heading(current.title, current.words)}
					<StepFields fields={current.fields} bind:answers />
					{@render problem()}
					<Button
						type="submit"
						size="lg"
						class="w-full"
						disabled={working || !complete(current, answers)}
					>
						{!last ? 'Continue' : working ? 'Working…' : flow.submit}
					</Button>
				</form>
			{/key}
		{/if}
		<div class="flex justify-between text-sm">
			{#if step !== 'why' && (at > 0 || ways.length > 1)}
				<button type="button" class="underline" onclick={back}>Back</button>
			{:else}<span></span>{/if}
			<button type="button" class="underline" onclick={leave}>Sign out</button>
		</div>
	</AuthFrame>
{/if}
