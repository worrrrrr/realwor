<script lang="ts">
	import {
		SquarePaddingLeft,
		Orbit,
		MessagesCircle,
		Bot,
		FolderKanban,
		Blocks,
		Palette,
		Settings
	} from '@lucide/svelte';

	let navItem = [
		{ icon: MessagesCircle, href: '/chat' },
		{ icon: Bot, href: '/agent' },
		{ icon: FolderKanban, href: '/project' },
		{ icon: Blocks, href: '/skill' }
	];
</script>
<aside class="flex flex-col justify-between">
    <header>

        <Orbit></Orbit>
        <SquarePaddingLeft></SquarePaddingLeft>
    </header>
    
    <footer>
        <Palette></Palette>
        <Settings></Settings>
    </footer>
</aside>