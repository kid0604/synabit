<script setup lang="ts">
import { ref, computed, toRef, watch } from 'vue';
import { useRouter } from 'vue-router';
import { invoke } from '@tauri-apps/api/core';
// Finance's own formatter. A ledger amount is minor units of the vault's
// currency (PeopleApp reads which), and this tab used to print it as US
// dollars in major units — a 150.000 ₫ dinner read "$150,000.00", a $15 one
// "$1,500.00".
import { formatCurrency } from '../finance/currency';
import { useNodeService } from '../../composables/useNodeService';
import { confirmDelete } from '../../composables/useConfirmDelete';
import { offerTrashUndo } from '../../composables/useTrashUndo';
import { Clock, Plus, PhoneCall, MessageSquare, Coffee, Gift, Users, Smile, Meh, Frown, ThumbsUp, X, CheckSquare, FileText, Zap, Filter, CreditCard, Repeat, Briefcase, Link2, CalendarHeart, Flower2 } from 'lucide-vue-next';
import { useRelationshipHealth } from './composables/useRelationshipHealth';
import { logger } from '../../utils/logger';
import { useI18n } from 'vue-i18n';
import { localDay, todayIso } from '../../shared/localDay';
import Worldline from '../../shared/components/Worldline.vue';

const props = defineProps<{
    person: any;
    vaultPath: string;
    linkedNodes: any[];
    allDebts?: any[];
    allTransactions?: any[];
}>();

const emit = defineEmits(['updated', 'open-linked-node']);

const router = useRouter();
const ns = useNodeService();
const { t, locale } = useI18n();

const personRef = toRef(props, 'person');
const { health } = useRelationshipHealth(personRef);

// Filter
const activeFilter = ref<string>('all');

const interactionTypes = [
    { value: 'meeting', label: 'people.interaction_meeting', icon: Users },
    { value: 'call', label: 'people.interaction_call', icon: PhoneCall },
    { value: 'message', label: 'people.interaction_message', icon: MessageSquare },
    { value: 'coffee', label: 'people.interaction_coffee', icon: Coffee },
    { value: 'gift', label: 'people.interaction_gift', icon: Gift },
    { value: 'other', label: 'people.interaction_other', icon: Clock },
];

const moodOptions = [
    { value: 'great', label: 'people.mood_great', icon: ThumbsUp },
    { value: 'good', label: 'people.mood_good', icon: Smile },
    { value: 'neutral', label: 'people.mood_neutral', icon: Meh },
    { value: 'difficult', label: 'people.mood_difficult', icon: Frown },
];

// --- Finance Data ---
const personDebts = computed(() => {
    if (!props.allDebts || !props.person) return [];
    return props.allDebts.filter(d => {
        if (d.personId && d.personId === props.person.id) return true;
        if (!d.personId && d.person && d.person.toLowerCase() === props.person.title.toLowerCase()) return true;
        return false;
    });
});

const personTransactions = computed(() => {
    if (!props.allTransactions || !props.person) return [];
    return props.allTransactions.filter(t => t.personId === props.person.id);
});
// --------------------

// Unified timeline: merge manual interactions + linked activity
const unifiedTimeline = computed(() => {
    const items: any[] = [];

    // Financial Transactions
    for (const tx of personTransactions.value) {
        items.push({
            id: `tx-${tx.id}`,
            date: tx.date,
            sortDate: new Date(tx.date).getTime(),
            source: 'finance',
            type: 'transaction',
            transaction: tx,
        });
    }

    // Debts
    for (const debt of personDebts.value) {
        items.push({
            id: `debt-${debt.id}`,
            date: debt.startDate,
            sortDate: new Date(debt.startDate).getTime(),
            source: 'finance',
            type: 'debt',
            debt: debt,
        });
    }

    // Manual interactions
    for (const i of interactions.value) {
        items.push({
            id: i.id,
            date: i.date,
            sortDate: new Date(i.date).getTime(),
            source: 'interaction',
            type: i.type,
            note: i.note,
            mood: i.mood,
        });
    }

    // What the timeline holds about them that nothing above shows
    for (const entry of timelineItems.value) {
        items.push({
            id: `timeline-${entry.id}`,
            date: entry.happened_from,
            sortDate: new Date(entry.happened_from).getTime(),
            source: 'timeline',
            type: entry.kind,
            title: timelineTitle(entry),
            span: entry.precision === 'range' ? spanText(entry) : '',
        });
    }

    // A frontmatter date WKWebView cannot parse, such as `2026-08-15 23:54:33`,
    // made `toISOString` throw and took the whole tab down with it. `localDay`
    // reads every shape a vault holds.
    const getNodeDate = (node: any) => {
        const stamp = node.properties?.created_at || node.created_at;
        if (stamp) {
            const day = localDay(stamp);
            const time = new Date(day).getTime();
            return { date: day, sortDate: Number.isNaN(time) ? 0 : time };
        }
        const time = Number(node.timestamp) || 0;
        return { date: time ? localDay(new Date(time).toISOString()) : '', sortDate: time };
    };

    // Linked Tasks
    for (const node of props.linkedNodes.filter(n => n.node_type === 'task')) {
        const { date, sortDate } = getNodeDate(node);
        items.push({
            id: `linked-${node.id}`,
            date,
            sortDate,
            source: 'task',
            type: 'task',
            title: node.title,
            status: node.properties?.status,
            node,
        });
    }

    // Linked Notes
    for (const node of props.linkedNodes.filter(n => n.node_type === 'note')) {
        const { date, sortDate } = getNodeDate(node);
        items.push({
            id: `linked-${node.id}`,
            date,
            sortDate,
            source: 'note',
            type: 'note',
            title: node.title,
            preview: (node.content || '').replace(/^---[\s\S]*?---\n?/, '').replace(/\[([^\]]*?)\]\([^)]*\)/g, '$1').trim().substring(0, 120),
            node,
        });
    }

    // Linked QuickCaps
    for (const node of props.linkedNodes.filter(n => n.node_type === 'quickcap')) {
        const { date, sortDate } = getNodeDate(node);
        items.push({
            id: `linked-${node.id}`,
            date,
            sortDate,
            source: 'quickcap',
            type: 'quickcap',
            title: node.content || node.title,
            node,
        });
    }

    // Sort descending by date
    items.sort((a, b) => b.sortDate - a.sortDate);
    return items;
});

const filteredTimeline = computed(() => {
    if (activeFilter.value === 'all') return unifiedTimeline.value;
    if (activeFilter.value === 'interactions') return unifiedTimeline.value.filter(i => i.source === 'interaction');
    if (activeFilter.value === 'linked') return unifiedTimeline.value.filter(i => i.source !== 'interaction');
    return unifiedTimeline.value.filter(i => i.type === activeFilter.value);
});

const filterOptions = computed(() => [
    { value: 'all', label: t('people.type_all'), count: unifiedTimeline.value.length },
    { value: 'interactions', label: t('people.interactions'), count: unifiedTimeline.value.filter(i => i.source === 'interaction').length },
    { value: 'linked', label: t('people.filter_linked'), count: unifiedTimeline.value.filter(i => i.source !== 'interaction').length },
]);

// Quick-add form
const showAddForm = ref(false);
const newInteraction = ref({
    type: 'meeting',
    date: todayIso(),
    note: '',
    mood: ''
});

const getTypeColor = (type: string) => {
    const colors: Record<string, string> = {
        meeting: 'bg-blue-100 text-blue-700 dark:bg-blue-900/30 dark:text-blue-300',
        call: 'bg-green-100 text-green-700 dark:bg-green-900/30 dark:text-green-300',
        message: 'bg-purple-100 text-purple-700 dark:bg-purple-900/30 dark:text-purple-300',
        coffee: 'bg-amber-100 text-amber-700 dark:bg-amber-900/30 dark:text-amber-300',
        gift: 'bg-pink-100 text-pink-700 dark:bg-pink-900/30 dark:text-pink-300',
        task: 'bg-indigo-100 text-indigo-700 dark:bg-indigo-900/30 dark:text-indigo-300',
        note: 'bg-yellow-100 text-yellow-700 dark:bg-yellow-900/30 dark:text-yellow-300',
        quickcap: 'bg-sky-100 text-sky-700 dark:bg-sky-900/30 dark:text-sky-300',
        transaction: 'bg-emerald-100 text-emerald-700 dark:bg-emerald-900/30 dark:text-emerald-300',
        debt: 'bg-orange-100 text-orange-700 dark:bg-orange-900/30 dark:text-orange-300',
        experience: 'bg-slate-100 text-slate-700 dark:bg-slate-800 dark:text-slate-300',
        connection: 'bg-orange-100 text-orange-700 dark:bg-orange-900/30 dark:text-orange-300',
        important_date: 'bg-rose-100 text-rose-700 dark:bg-rose-900/30 dark:text-rose-300',
        death: 'bg-stone-100 text-stone-600 dark:bg-stone-800 dark:text-stone-300',
        other: 'bg-gray-100 text-gray-700 dark:bg-gray-800 dark:text-gray-300',
    };
    return colors[type] || colors.other;
};

const getTypeIcon = (type: string) => {
    const icons: Record<string, any> = {
        meeting: Users, call: PhoneCall, message: MessageSquare,
        coffee: Coffee, gift: Gift, task: CheckSquare,
        note: FileText, quickcap: Zap, transaction: Repeat, debt: CreditCard, other: Clock,
        experience: Briefcase, connection: Link2, important_date: CalendarHeart, death: Flower2,
    };
    return icons[type] || Clock;
};

const getTypeLabel = (type: string) => {
    const found = interactionTypes.find(t => t.value === type);
    if (found) return t(found.label);
    const labels: Record<string, string> = {
        task: t('people.item_task'), note: t('people.item_note'), quickcap: t('people.item_quickcap'), transaction: t('people.item_transaction'), debt: t('people.item_debt'),
        experience: t('people.timeline_work'), connection: t('people.timeline_relationship'),
        important_date: t('people.timeline_important_date'), death: t('people.timeline_passed_away'),
    };
    return labels[type] || type;
};

const getMoodIcon = (mood: string) => moodOptions.find(m => m.value === mood)?.icon || null;

const formatDate = (dateStr: string) => {
    if (!dateStr) return '';
    const d = new Date(dateStr);
    const now = new Date();
    const dDay = new Date(d.getFullYear(), d.getMonth(), d.getDate());
    const nDay = new Date(now.getFullYear(), now.getMonth(), now.getDate());
    const diffDays = Math.round((nDay.getTime() - dDay.getTime()) / (1000 * 60 * 60 * 24));
    if (diffDays === 0) return t('people.today');
    if (diffDays === 1) return t('people.yesterday');
    if (diffDays < 7) return t('people.days_ago', { days: diffDays });
    return d.toLocaleDateString(locale.value, { month: 'short', day: 'numeric', year: 'numeric' });
};


const resetForm = () => {
    newInteraction.value = { type: 'meeting', date: todayIso(), note: '', mood: '' };
    showAddForm.value = false;
};

/**
 * Every interaction with this person, as its own node.
 *
 * They used to be an array inside the person's frontmatter. A `.md` file is
 * merged character by character when two devices have both changed it, which
 * is right for prose and wrong for a list of objects in YAML — an interleave
 * produces something neither device wrote. One file each has nothing to
 * merge, and a person's file stops growing with every coffee.
 */
const interactions = ref<any[]>([]);

const loadInteractions = async () => {
    if (!props.person?.id) { interactions.value = []; return; }
    try {
        const nodes = await invoke<any[]>('person_interactions', { personId: props.person.id });
        interactions.value = nodes.map(node => ({
            id: node.id,
            type: node.properties?.interaction_type || 'other',
            date: node.properties?.date || '',
            mood: node.properties?.mood || '',
            note: node.content?.trim() || '',
        }));
    } catch (e) {
        logger.error('Failed to load interactions', e);
        interactions.value = [];
    }
};

watch(() => props.person?.id, loadInteractions, { immediate: true });

/**
 * What the timeline knows about this person that nothing else on this tab
 * shows: where they worked, when a relationship began and ended, the dates
 * that matter, and the day they died. Interactions are left to
 * `person_interactions`, which carries their note and mood.
 */
// What the vault dates to this person. `moment` and `event` are what the new
// event model writes — without them the list stayed on the old four kinds and
// showed nothing for the events the compose box had just written, while the
// worldline above it counted them.
const TIMELINE_KINDS = ['experience', 'connection', 'important_date', 'death', 'moment', 'event'];
const OPEN_END = '9999-12-31';
const timelineItems = ref<any[]>([]);

const loadTimeline = async () => {
    if (!props.person?.id) { timelineItems.value = []; return; }
    try {
        const entries = await invoke<any[]>('timeline_about', { vaultPath: props.vaultPath, nodeId: props.person.id });
        // A relationship written on both people arrives once, on this person's
        // side, from `timeline_about`.
        timelineItems.value = entries.filter(entry => TIMELINE_KINDS.includes(entry.kind));
    } catch (e) {
        logger.error('Failed to load the timeline', e);
        timelineItems.value = [];
    }
};

watch(() => props.person?.id, loadTimeline, { immediate: true });

const timelineTitle = (entry: any) => {
    switch (entry.kind) {
        case 'death': return t('people.timeline_passed_away');
        case 'experience': return entry.title || t('people.timeline_work');
        case 'connection': return entry.title || t('people.timeline_relationship');
        case 'moment':
        case 'event': return entry.title;
        default: return entry.title || t('people.timeline_important_date');
    }
};

const spanText = (entry: any) =>
    `${formatDate(entry.happened_from)} – ${entry.happened_to === OPEN_END ? t('people.timeline_ongoing') : formatDate(entry.happened_to)}`;

const saveInteraction = async () => {
    if (!newInteraction.value.note.trim()) return;
    const { type, date, mood, note } = newInteraction.value;
    try {
        await ns.writeNode({
            relPath: `People/Interactions/${crypto.randomUUID()}.md`,
            title: `${getTypeLabel(type)} · ${props.person.title}`,
            nodeType: 'interaction',
            properties: {
                // The person's own identity, so the link survives their file
                // being moved or renamed.
                person_id: props.person.properties?.node_id || props.person.id,
                interaction_type: type,
                date,
                mood: mood || null,
            },
            content: note.trim(),
            eventType: 'created',
        });
        // The cadence counts from the last time there was contact, and this
        // was contact.
        await ns.writeNode({
            relPath: props.person.id,
            title: props.person.title,
            nodeType: 'person',
            properties: { last_contacted: date },
        });
        resetForm();
        await loadInteractions();
        emit('updated');
    } catch (e) {
        logger.error('Failed to save interaction', e);
    }
};

/** Into the Trash, not unlinked; asks only with "Ask before deleting" on. */
const deleteInteraction = async (item: any) => {
    if (!(await confirmDelete({ name: getTypeLabel(item.type) }))) return;
    const id = item.id;
    try {
        const trashedTo = await ns.trashNode({ relPath: id });
        await loadInteractions();
        emit('updated');
        offerTrashUndo({
            vaultPath: props.vaultPath, name: getTypeLabel(item.type), trashedTo,
            onRestored: async () => { await loadInteractions(); emit('updated'); },
        });
    } catch (e) {
        logger.error('Failed to delete interaction', e);
    }
};

/** Rows that stand for another node, as opposed to facts kept on this tab. */
const isOpenable = (item: any) => item.source !== 'interaction' && item.source !== 'timeline';

const handleLinkedClick = (item: any) => {
    if (item.node) {
        emit('open-linked-node', item.node);
    } else if (item.source === 'finance') {
        if (item.type === 'transaction') {
            router.push({ name: 'finance', query: { txId: item.transaction.id, date: item.transaction.date } });
        } else if (item.type === 'debt') {
            router.push({ name: 'finance', query: { view: 'debts', debtId: item.debt.id } });
        }
    }
};
</script>

<template>
    <div class="space-y-4">
        <!-- When the vault says they were around. Worked out from events that
             name them, not from anything declared. -->
        <Worldline :vault-path="vaultPath" :node-id="person?.id ?? ''" />

        <!-- Health Banner -->
        <div v-if="health.status !== 'unknown'" :class="['flex items-center gap-3 px-4 py-3 rounded-xl border', health.bgColor, health.status === 'overdue' ? 'border-red-200 dark:border-red-900/30' : health.status === 'due_soon' ? 'border-yellow-200 dark:border-yellow-900/30' : 'border-transparent']">
            <!-- Progress Ring -->
            <div class="relative w-10 h-10 flex-shrink-0">
                <svg class="w-10 h-10 -rotate-90" viewBox="0 0 36 36">
                    <circle cx="18" cy="18" r="15.5" fill="none" stroke="currentColor" stroke-width="2.5" class="text-gray-200 dark:text-gray-400" />
                    <circle cx="18" cy="18" r="15.5" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"
                        :class="health.color"
                        :stroke-dasharray="`${health.percent * 0.975} 100`" />
                </svg>
                <span class="absolute inset-0 flex items-center justify-center text-xs font-bold" :class="health.color">{{ health.percent }}</span>
            </div>
            <div class="flex-1 min-w-0">
                <p class="text-sm font-semibold" :class="health.color">{{ $t(health.label) }}</p>
                <p class="text-xs text-gray-500 dark:text-gray-400">
                    <template v-if="health.daysSinceContact !== null">{{ $t('people.last_contact_days', { days: health.daysSinceContact }) }}</template>
                    <template v-if="health.nextContactDue !== null && health.nextContactDue > 0"> · {{ $t('people.due_in_days', { days: health.nextContactDue }) }}</template>
                    <template v-else-if="health.nextContactDue !== null && health.nextContactDue <= 0"> · {{ $t('people.days_overdue', { days: Math.abs(health.nextContactDue) }) }}</template>
                </p>
            </div>
            <div class="text-right flex-shrink-0">
                <p class="text-lg font-bold" :class="health.color">{{ health.interactionCount }}</p>
                <p class="text-xs text-gray-500 dark:text-gray-400 uppercase">{{ $t('people.interactions_lower') }}</p>
            </div>
        </div>

        <!-- Add Button / Form -->
        <div v-if="!showAddForm">
            <button @click="showAddForm = true" class="w-full flex items-center justify-center gap-2 py-3 border-2 border-dashed border-gray-300 dark:border-gray-600 rounded-xl text-sm text-gray-500 dark:text-gray-400 hover:border-blue-400 hover:text-blue-500 transition-colors">
                <Plus class="w-4 h-4" /> {{ $t('people.log_interaction') }}
            </button>
        </div>

        <!-- Inline Add Form -->
        <div v-else class="bg-surface dark:bg-surface-dark border border-blue-200 dark:border-blue-800 rounded-xl p-4 space-y-4 shadow-sm">
            <div class="flex flex-wrap gap-2">
                <button v-for="t in interactionTypes" :key="t.value" @click="newInteraction.type = t.value"
                    :class="['flex items-center gap-1.5 px-3 py-1.5 rounded-lg text-xs font-medium transition-all',
                        newInteraction.type === t.value
                            ? getTypeColor(t.value) + ' ring-2 ring-offset-1 ring-blue-500/50'
                            : 'bg-gray-100 dark:bg-gray-800 text-gray-600 dark:text-gray-400 hover:bg-gray-200 dark:hover:bg-gray-700']">
                    <component :is="t.icon" class="w-3.5 h-3.5" /> {{ $t(t.label) }}
                </button>
            </div>
            <input v-model="newInteraction.date" type="date" class="w-full px-3 py-2 bg-base dark:bg-base-dark border border-border dark:border-border-dark rounded-lg text-sm focus:ring-2 focus:ring-blue-500 outline-none" />
            <textarea v-model="newInteraction.note" :placeholder="$t('people.what_happened_ph')" rows="2"
                class="w-full px-3 py-2 bg-base dark:bg-base-dark border border-border dark:border-border-dark rounded-lg text-sm focus:ring-2 focus:ring-blue-500 outline-none resize-none"
                @keydown.meta.enter="saveInteraction"></textarea>
            <div class="flex items-center gap-2">
                <span class="text-xs text-gray-500 dark:text-gray-400">{{ $t('people.mood') }}</span>
                <button v-for="m in moodOptions" :key="m.value" @click="newInteraction.mood = newInteraction.mood === m.value ? '' : m.value"
                    :class="['p-1.5 rounded-lg transition-all', newInteraction.mood === m.value ? 'bg-blue-100 dark:bg-blue-900/30 ring-1 ring-blue-500' : 'hover:bg-gray-100 dark:hover:bg-gray-800']" :title="$t(m.label)" :aria-label="$t(m.label)" :aria-pressed="newInteraction.mood === m.value">
                    <component :is="m.icon" class="w-4 h-4" :class="newInteraction.mood === m.value ? 'text-blue-600 dark:text-blue-400' : 'text-gray-500'" />
                </button>
            </div>
            <div class="flex justify-end gap-2">
                <button @click="resetForm" class="px-3 py-1.5 text-sm text-gray-500 dark:text-gray-400 hover:bg-gray-100 dark:hover:bg-gray-800 rounded-lg transition-colors">{{ $t('people.cancel') }}</button>
                <button @click="saveInteraction" :disabled="!newInteraction.note.trim()" class="btn-primary disabled:opacity-50">{{ $t('people.save') }}</button>
            </div>
        </div>

        <!-- Filter Bar -->
        <div v-if="unifiedTimeline.length > 0" class="flex items-center gap-2">
            <Filter class="w-3.5 h-3.5 text-gray-500 dark:text-gray-400" />
            <button v-for="f in filterOptions" :key="f.value" @click="activeFilter = f.value"
                :class="['px-2.5 py-1 text-xs rounded-md font-medium transition-all',
                    activeFilter === f.value
                        ? 'bg-blue-100 text-blue-700 dark:bg-blue-900/30 dark:text-blue-300'
                        : 'text-gray-500 hover:bg-gray-100 dark:hover:bg-gray-800']">
                {{ f.label }} <span class="opacity-60">({{ f.count }})</span>
            </button>
        </div>

        <!-- Empty State -->
        <div v-if="filteredTimeline.length === 0 && !showAddForm" class="text-center py-10 bg-gray-50 dark:bg-gray-800/50 rounded-xl border border-dashed border-gray-300 dark:border-gray-700">
            <Clock class="w-10 h-10 mx-auto mb-3 text-gray-500 dark:text-gray-400" aria-hidden="true" />
            <p class="text-gray-500 dark:text-gray-400">{{ $t('people.no_activity') }}</p>
            <p class="text-xs text-gray-500 dark:text-gray-400 mt-1">{{ $t('people.log_interaction_desc') }} <code class="bg-gray-200 dark:bg-gray-700 px-1 py-0.5 rounded">[[{{ person.title }}]]</code> {{ $t('people.in_a_note') }}</p>
        </div>

        <!-- Unified Timeline -->
        <div v-else class="relative">
            <div class="absolute left-5 top-0 bottom-0 w-px bg-gray-200 dark:bg-gray-700"></div>
            <div class="space-y-4">
                <div v-for="item in filteredTimeline" :key="item.id" class="relative flex gap-4 pl-1 group"
                    :class="isOpenable(item) ? 'cursor-pointer' : ''"
                    @click="isOpenable(item) && handleLinkedClick(item)">
                    <!-- Dot -->
                    <div :class="['w-10 h-10 rounded-full flex items-center justify-center flex-shrink-0 z-10', getTypeColor(item.type)]">
                        <component :is="getTypeIcon(item.type)" class="w-4 h-4" />
                    </div>
                    <!-- Content -->
                    <div class="flex-1 bg-surface dark:bg-surface-dark border border-border dark:border-border-dark rounded-xl p-4 min-w-0"
                         :class="isOpenable(item) ? 'hover:shadow-sm border-l-2 border-l-gray-300 dark:border-l-gray-600' : ''">
                        <div class="flex items-start justify-between gap-2 mb-1">
                            <div class="flex items-center gap-2 min-w-0">
                                <span class="text-xs font-semibold uppercase tracking-wider flex-shrink-0"
                                    :class="getTypeColor(item.type).split(' ').filter((c: string) => c.startsWith('text-')).join(' ')">
                                    {{ getTypeLabel(item.type) }}
                                </span>

                                <component v-if="item.mood && getMoodIcon(item.mood)" :is="getMoodIcon(item.mood)" class="w-3.5 h-3.5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                            </div>
                            <div class="flex items-center gap-1 flex-shrink-0">
                                <span class="text-xs text-gray-500 dark:text-gray-400">{{ formatDate(item.date) }}</span>
                                <button v-if="item.source === 'interaction'" @click.stop="deleteInteraction(item)"
                                    class="p-1 rounded opacity-0 group-hover:opacity-100 group-focus-within:opacity-100 pointer-coarse:opacity-100 hover:bg-red-50 dark:hover:bg-red-900/20 text-gray-500 dark:text-gray-400 hover:text-red-500 transition-all" :aria-label="$t('people.delete_interaction')">
                                    <X class="w-3 h-3" />
                                </button>
                            </div>
                        </div>
                        <!-- Interaction note -->
                        <p v-if="item.source === 'interaction'" class="text-sm text-gray-700 dark:text-gray-300 whitespace-pre-wrap">{{ item.note }}</p>
                        <!-- From the timeline -->
                        <template v-else-if="item.source === 'timeline'">
                            <p class="text-sm font-medium text-gray-800 dark:text-gray-200">{{ item.title }}</p>
                            <p v-if="item.span" class="text-xs text-gray-500 dark:text-gray-400 mt-1 tabular-nums">{{ item.span }}</p>
                        </template>
                        <!-- Linked node -->
                        <template v-else-if="item.source !== 'finance'">
                            <p class="text-sm font-medium text-blue-600 dark:text-blue-400 truncate">{{ item.title }}</p>
                            <p v-if="item.preview" class="text-xs text-gray-500 dark:text-gray-400 mt-1 line-clamp-2">{{ item.preview }}</p>
                            <div v-if="item.status" class="mt-1">
                                <span :class="['text-xs px-1.5 py-0.5 rounded', item.status === 'completed' ? 'bg-green-100 text-green-700 dark:bg-green-900/30 dark:text-green-300' : 'bg-gray-100 text-gray-600 dark:bg-gray-800 dark:text-gray-400']">
                                    {{ item.status }}
                                </span>
                            </div>
                        </template>
                        <!-- Finance block -->
                        <template v-else>
                            <div v-if="item.type === 'transaction'">
                                <p class="text-sm font-medium" :class="item.transaction.type === 'income' ? 'text-green-600' : item.transaction.type === 'expense' ? 'text-red-600' : 'text-blue-600'">
                                    {{ item.transaction.type === 'income' ? '+' : item.transaction.type === 'expense' ? '-' : '' }}{{ formatCurrency(item.transaction.amount) }}
                                </p>
                                <p class="text-xs text-gray-600 dark:text-gray-400 mt-1">{{ item.transaction.category }} <span v-if="item.transaction.note">· {{ item.transaction.note }}</span></p>
                            </div>
                            <div v-else-if="item.type === 'debt'">
                                <p class="text-sm font-medium" :class="item.debt.type === 'lend' ? 'text-green-600' : 'text-red-600'">
                                    {{ $t(item.debt.type === 'lend' ? 'people.debt_lent' : 'people.debt_borrowed', { amount: formatCurrency(item.debt.totalAmount) }) }}
                                </p>
                                <p v-if="item.debt.note" class="text-xs text-gray-600 dark:text-gray-400 mt-1">{{ item.debt.note }}</p>
                                <div class="mt-2 text-xs">
                                    <span v-if="item.debt.status === 'active'" class="px-2 py-0.5 rounded-full font-medium" :class="item.debt.type === 'lend' ? 'bg-green-100 text-green-700 dark:bg-green-900/30 dark:text-green-300' : 'bg-red-100 text-red-700 dark:bg-red-900/30 dark:text-red-300'">
                                        {{ $t('people.remaining') }} {{ formatCurrency(item.debt.totalAmount - item.debt.paidAmount) }}
                                    </span>
                                    <span v-else class="px-2 py-0.5 rounded-full bg-gray-200 dark:bg-gray-700 text-gray-600 dark:text-gray-400 font-medium">{{ $t('people.paid') }}</span>
                                </div>
                            </div>
                        </template>
                    </div>
                </div>
            </div>
        </div>
    </div>
</template>
