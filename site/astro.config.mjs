// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// Rimble Text のドキュメントサイト。Cloudflare Workers の静的アセット（rimble-text.io）で公開する。
export default defineConfig({
	site: 'https://rimble-text.io',
	integrations: [
		starlight({
			title: 'Rimble Text',
			description: 'Rust 製の macOS 用テキストエディタ。速く、大きなファイルも開け、未保存の編集を失わない。',
			favicon: '/favicon.svg',
			logo: { src: './src/assets/logo.svg', alt: 'Rimble Text' },
			locales: { root: { label: '日本語', lang: 'ja' } },
			social: [
				{ icon: 'github', label: 'GitHub', href: 'https://github.com/hidemikimura/rimble-text' },
			],
			customCss: ['./src/styles/custom.css'],
			lastUpdated: false,
			sidebar: [
				{
					label: 'はじめに',
					items: [
						{ label: 'Rimble Text とは', slug: 'guide/introduction' },
						{ label: 'インストールと更新', slug: 'guide/install' },
					],
				},
				{
					label: '使い方',
					items: [
						{ label: '編集とタブ', slug: 'guide/editing' },
						{ label: 'シンタックスハイライト', slug: 'guide/syntax-highlighting' },
						{ label: '複数カーソル', slug: 'guide/multi-cursor' },
						{ label: '検索と置換', slug: 'guide/find' },
						{ label: 'コマンドパレット', slug: 'guide/command-palette' },
						{ label: 'JSON の整形と圧縮', slug: 'guide/json' },
						{ label: 'Markdown のプレビュー', slug: 'guide/markdown-preview' },
						{ label: 'CSV・TSV のプレビュー', slug: 'guide/csv-preview' },
						{ label: '文字コードと改行コード', slug: 'guide/encoding' },
						{ label: '大きなファイル', slug: 'guide/large-files' },
						{ label: '未保存の編集の復元', slug: 'guide/session' },
					],
				},
				{
					label: 'カスタマイズ',
					items: [
						{ label: '設定', slug: 'settings/settings' },
						{ label: 'キーバインド', slug: 'settings/keymap' },
						{ label: '配色', slug: 'settings/color-scheme' },
					],
				},
				{
					label: 'リファレンス',
					items: [
						{ label: 'キーボードショートカット', slug: 'reference/shortcuts' },
						{ label: 'よくある質問', slug: 'reference/faq' },
					],
				},
			],
		}),
	],
});
