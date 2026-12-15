export interface ThemeTokens {
    id: string;
    name: string;
    mode: 'dark' | 'light';
    bg: string;
    surface: string;
    surface2: string;
    fg: string;
    muted: string;
    border: string;
    accent: string;
    accentHover: string;
    accentFg: string;
}

export const THEME_PRESETS: ThemeTokens[] = [
    {
        id: 'obsidian-indigo',
        name: 'Obsidian Indigo',
        mode: 'dark',
        bg: '#09090b',
        surface: '#121216',
        surface2: '#222229',
        fg: '#f4f4f5',
        muted: '#a1a1aa',
        border: '#27272a',
        accent: '#6366f1',
        accentHover: '#4f46e5',
        accentFg: '#ffffff'
    },
    {
        id: 'cyber-midnight',
        name: 'Cyber Midnight',
        mode: 'dark',
        bg: '#060b14',
        surface: '#0d1524',
        surface2: '#172338',
        fg: '#e2e8f0',
        muted: '#94a3b8',
        border: '#1e293b',
        accent: '#06b6d4',
        accentHover: '#0891b2',
        accentFg: '#042f2e'
    },
    {
        id: 'forest-terminal',
        name: 'Forest Terminal',
        mode: 'dark',
        bg: '#07110d',
        surface: '#0d1c16',
        surface2: '#162d23',
        fg: '#ecfdf5',
        muted: '#86efac',
        border: '#1b382c',
        accent: '#10b981',
        accentHover: '#059669',
        accentFg: '#022c22'
    },
    {
        id: 'amber-noir',
        name: 'Amber Noir',
        mode: 'dark',
        bg: '#0e0b09',
        surface: '#1a1410',
        surface2: '#2a2019',
        fg: '#fef3c7',
        muted: '#b49a82',
        border: '#32261e',
        accent: '#f59e0b',
        accentHover: '#d97706',
        accentFg: '#1c1917'
    },
    {
        id: 'rose-velvet',
        name: 'Rose Velvet',
        mode: 'dark',
        bg: '#11090e',
        surface: '#1c1017',
        surface2: '#2d1924',
        fg: '#fdf2f8',
        muted: '#d8a6c0',
        border: '#381e2c',
        accent: '#ec4899',
        accentHover: '#db2777',
        accentFg: '#ffffff'
    },
    {
        id: 'nord-frost',
        name: 'Nordic Frost',
        mode: 'dark',
        bg: '#1e222a',
        surface: '#262b35',
        surface2: '#323846',
        fg: '#eceff4',
        muted: '#9aa5b8',
        border: '#3b4252',
        accent: '#88c0d0',
        accentHover: '#70afc2',
        accentFg: '#1e222a'
    },
    {
        id: 'clean-snow',
        name: 'Clean Snow (Light)',
        mode: 'light',
        bg: '#f8fafc',
        surface: '#ffffff',
        surface2: '#e2e8f0',
        fg: '#0f172a',
        muted: '#64748b',
        border: '#e2e8f0',
        accent: '#4f46e5',
        accentHover: '#4338ca',
        accentFg: '#ffffff'
    },
    {
        id: 'warm-paper',
        name: 'Warm Paper (Light)',
        mode: 'light',
        bg: '#f7f3eb',
        surface: '#fffdf9',
        surface2: '#ebe3d5',
        fg: '#292524',
        muted: '#78716c',
        border: '#e5dccb',
        accent: '#d97706',
        accentHover: '#b45309',
        accentFg: '#ffffff'
    }
];

function hslToHex(h: number, s: number, l: number): string {
    const sn = s / 100;
    const ln = l / 100;
    const k = (n: number) => (n + h / 30) % 12;
    const a = sn * Math.min(ln, 1 - ln);
    const f = (n: number) => ln - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)));
    const toHex = (x: number) =>
        Math.round(x * 255)
            .toString(16)
            .padStart(2, '0');
    return `#${toHex(f(0))}${toHex(f(8))}${toHex(f(4))}`;
}

export function generateRandomTheme(forceMode?: 'dark' | 'light'): ThemeTokens {
    const mode: 'dark' | 'light' = forceMode ?? (Math.random() > 0.25 ? 'dark' : 'light');
    const baseHue = Math.floor(Math.random() * 360);
    const accentHue = (baseHue + (Math.random() > 0.5 ? 35 : 180) + Math.floor(Math.random() * 40)) % 360;
    const sat = 12 + Math.floor(Math.random() * 20);
    const accentSat = 68 + Math.floor(Math.random() * 25);

    if (mode === 'dark') {
        const accentL = 55 + Math.floor(Math.random() * 12);
        return {
            id: 'custom',
            name: `Random Dark #${baseHue}`,
            mode: 'dark',
            bg: hslToHex(baseHue, sat, 5),
            surface: hslToHex(baseHue, sat + 3, 9),
            surface2: hslToHex(baseHue, sat + 5, 16),
            fg: hslToHex(baseHue, 12, 95),
            muted: hslToHex(baseHue, 10, 64),
            border: hslToHex(baseHue, sat + 4, 18),
            accent: hslToHex(accentHue, accentSat, accentL),
            accentHover: hslToHex(accentHue, accentSat, accentL - 8),
            accentFg: accentL > 62 ? '#09090b' : '#ffffff'
        };
    }

    const accentL = 44 + Math.floor(Math.random() * 10);
    return {
        id: 'custom',
        name: `Random Light #${baseHue}`,
        mode: 'light',
        bg: hslToHex(baseHue, sat + 5, 96),
        surface: '#ffffff',
        surface2: hslToHex(baseHue, sat + 8, 90),
        fg: hslToHex(baseHue, 25, 11),
        muted: hslToHex(baseHue, 12, 44),
        border: hslToHex(baseHue, sat + 8, 86),
        accent: hslToHex(accentHue, accentSat, accentL),
        accentHover: hslToHex(accentHue, accentSat, accentL - 7),
        accentFg: '#ffffff'
    };
}

export function applyThemeToDom(theme: ThemeTokens) {
    if (typeof document === 'undefined') return;
    const root = document.documentElement;
    root.style.setProperty('--theme-bg', theme.bg);
    root.style.setProperty('--theme-surface', theme.surface);
    root.style.setProperty('--theme-surface-2', theme.surface2);
    root.style.setProperty('--theme-fg', theme.fg);
    root.style.setProperty('--theme-muted', theme.muted);
    root.style.setProperty('--theme-border', theme.border);
    root.style.setProperty('--theme-accent', theme.accent);
    root.style.setProperty('--theme-accent-hover', theme.accentHover);
    root.style.setProperty('--theme-accent-fg', theme.accentFg);
    root.classList.toggle('dark', theme.mode === 'dark');
    root.style.colorScheme = theme.mode;
    try {
        localStorage.setItem('app_theme', JSON.stringify(theme));
    } catch {
        // ignore storage quota errors
    }
}