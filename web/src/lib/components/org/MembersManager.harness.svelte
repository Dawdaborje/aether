<!-- Test only: gives the component the query client it needs. -->
<script lang="ts">
	import { QueryClient, QueryClientProvider } from '@tanstack/svelte-query';
	import type { ComponentProps } from 'svelte';
	import MembersManager from './MembersManager.svelte';

	let props: ComponentProps<typeof MembersManager> = $props();
</script>

<QueryClientProvider client={new QueryClient()}>
	<MembersManager {...props} />
</QueryClientProvider>
