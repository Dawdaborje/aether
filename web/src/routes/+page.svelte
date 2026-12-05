<script lang="ts">
	import { onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { useQueryClient } from '@tanstack/svelte-query';
	import { fetchMe, ServerUnavailableError } from '$lib/auth/api';
	import { gotoLanding } from '$lib/auth/landing';
	import { fetchSetupStatus } from '$lib/setup/api';

	// /web has no content of its own. It decides where to go before anything is drawn, so nobody
	// sees the sign-in form on the way to a page they can already open. (It cannot be a plain
	// redirect in a `load`: the app is prerendered, which would bake in a redirect to /login.)
	const client = useQueryClient();

	onMount(async () => {
		const [setup, me] = await Promise.all([
			fetchSetupStatus(),
			// An outage is not "logged out": sign-in reports it in its own words.
			client
				.fetchQuery({ queryKey: ['auth', 'me'], queryFn: fetchMe, staleTime: 0, retry: false })
				.catch((err) => {
					if (err instanceof ServerUnavailableError) return null;
					throw err;
				})
		]);
		if (setup?.needs_setup) await goto(resolve('/setup'), { replaceState: true });
		else if (me) await gotoLanding(me.user, { replaceState: true });
		else await goto(resolve('/login'), { replaceState: true });
	});
</script>

<div class="min-h-screen w-full bg-background" aria-busy="true"></div>
