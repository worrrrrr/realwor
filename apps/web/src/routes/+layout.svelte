<script>
	import Rails from '#lib/components/layout/Rails.svelte';
	import SidebarLeft from '#lib/components/layout/SidebarLeft.svelte';
	import SidebarRight from '#lib/components/layout/SidebarRight.svelte';
	import './layout.css';
	let { children } = $props();
</script>

<div class="flex h-dvh">
	<Rails></Rails>
	<SidebarLeft></SidebarLeft>
	<main class="flex-1">
		{@render children()}
	</main>
	<SidebarRight></SidebarRight>
</div>
