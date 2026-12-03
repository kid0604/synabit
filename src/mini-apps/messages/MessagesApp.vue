<script setup lang="ts">
import { ref, onMounted, onUnmounted, onActivated, onDeactivated, watch, computed } from 'vue';
import { useSidebarResize } from '../../composables/useSidebarResize';
import { paneShare, sidebarRoom, openBeside, followLink, closePane, SOMEWHERE_TO_START } from '../../shared/syn/pane';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useI18n } from 'vue-i18n';
import { routeForNode } from '../../shared/nodeRoutes';
import { WEB_SOURCE } from './types';
import { Loader2, Settings, Download, ChevronLeft, Zap, ScrollText, GitBranch, PowerOff, Bell, Globe, PanelLeftClose, PanelLeftOpen, Activity, CalendarClock, FoldHorizontal, UnfoldHorizontal } from 'lucide-vue-next';
import { logger } from '../../utils/logger';
import synAvatar from '../../assets/syn-avatar.jpg';

import ChatSidebar, { type Selection } from './components/ChatSidebar.vue';
import ChatPanel from './components/ChatPanel.vue';
import NotificationCard from './components/NotificationCard.vue';
import ModelSelector from './components/ModelSelector.vue';
import RunInspector from './components/RunInspector.vue';
import BoardPane from './components/BoardPane.vue';
import { keepAsBoard, type KeptBoard } from './keepAsBoard';
import ThreadPanel from './components/ThreadPanel.vue';
import UndoToast from '../../shared/components/UndoToast.vue';
import { useUndoableAction } from '../../composables/useUndoableAction';
import { confirmDelete } from '../../composables/useConfirmDelete';
import InstructionsPanel from './components/InstructionsPanel.vue';
import ActivityPanel from './components/ActivityPanel.vue';
import RoutinesPanel from './components/RoutinesPanel.vue';
import SynHub from './components/SynHub.vue';
import { useSynDeveloper } from '../../shared/syn/useSynDeveloper';
import ModelTier from './components/ModelTier.vue';
import SynSetupCard from './components/SynSetupCard.vue';
import { useSynActivity } from './composables/useSynActivity';

import { useSynChat } from './composables/useSynChat';
import { useSynConsent } from './composables/useSynConsent';
import { useSynChoice } from './composables/useSynChoice';
import { useSynWrites } from './composables/useSynWrites';
import { useSynConnectorProposal } from './composables/useSynConnectorProposal';
import { useSynModels } from './composables/useSynModels';
import { useThreads, type ThreadState } from '../../shared/syn/useThreads';
import { useSynEnabled, SETTINGS_SAVED } from '../../shared/syn/useSynEnabled';
import { useSettings } from '../../composables/useSettings';
import { usePlatform } from '../../composables/usePlatform';
import type { SynProviderId } from './composables/useSynSettings';
import { tidyComposerText } from '../../shared/syn/composerText';
import { useNodeService } from '../../composables/useNodeService';
import type { ConsentReply, SynConversation, SynConversationFull, SynMessage } from './types';

/**
 * Trying a skill by hand.
 *
 * It writes the request into the composer and stops. The roadmap asks for a
 * skill to be runnable from the screen rather than only when the model picks
 * it, and the reason it gives is the right one: a person needs to see what a
 * skill does before trusting it. Sending on their behalf would be the opposite
 * of that — they would find out what it does by having it done.
 */
const chatPanel = ref<{ prefill: (text: string) => void } | null>(null);

/**
 * The question Syn stopped on, if it has — shown only in the conversation
 * whose run stopped. The store is app-wide, because the ask bar has to see it
 * too; which conversation it belongs to is in the question. See
 * `useSynConsent`.
 */
const {
  pendingIn: consentPendingIn,
  refresh: refreshConsent,
  error: consentError,
  answering: consentAnswering,
  answer: answerConsent,
} = useSynConsent(() => props.vaultPath);
const consentHere = computed(() => consentPendingIn(activeConversationId.value));

/**
 * Answer the permission question, then carry on with what was already asked.
 *
 * Not a new message: nobody typed anything. The run that stopped is over, and
 * the question still on the table is the last one the person actually asked —
 * so the stopped run's id goes back, and the backend takes both the question
 * and **the call that run was about to make** from it. Without that second
 * half, permission granted for one page was followed by a fresh search: see
 * `run::Run::pending_call`.
 *
 * A refusal carries on too. The tool comes back refused, and Syn says so; the
 * alternative is the thing this was written to fix, which is a card that asks,
 * accepts an answer, and then says nothing at all.
 */
const onConsent = async (choice: ConsentReply) => {
  // Read before answering: the composable clears the card, and with it the id
  // of the run whose pending call the resume has to pick up — and the
  // conversation that run belongs to.
  //
  // That conversation, not whichever one is open. They are the same today,
  // because the card is only drawn in its own conversation, but the resume
  // used to go to `activeConversationId` on the assumption that they always
  // would be — and a card shown in the wrong place then carried the work on in
  // the wrong place too.
  const stopped = consentHere.value?.run_id;
  const id = consentHere.value?.conversation_id;
  const wasAsked = await answerConsent(choice, id);
  if (!wasAsked || !stopped) return;
  if (!id) return;

  // Whether the answer lands on screen. Somebody may have moved to another
  // conversation while the answer was being recorded; the work carries on in
  // its own either way, and is there when they go back to it.
  const onScreen = () => activeConversationId.value === id;

  // The stopped run left an assistant turn with no words in it. The backend
  // drops its copy; this drops the one on screen, so the answer replaces it
  // rather than appearing under it.
  const last = activeMessages.value[activeMessages.value.length - 1];
  if (onScreen() && last?.role === 'assistant' && !last.content.trim()) activeMessages.value.pop();

  const response = await sendMessage(props.vaultPath, id, '', {
    model: selectedModel.value || undefined,
    resumeRun: stopped,
  });
  if (response) {
    if (onScreen()) activeMessages.value.push(response);
    // Put away whether or not it landed on screen: the answer is saved with
    // its conversation, and is there when somebody goes back to it.
    clearStreaming(id);
  }
};

/**
 * The *which one* Syn stopped on. A different question from consent — see
 * `syn::ambiguity` — and it used to be answered a different way: the pick went
 * into the composer and nothing started, so saying *go on* was the person's
 * move.
 *
 * It carries on now, the way consent does. Picking one *is* saying which to go
 * on with — nobody picked a note from three to then not proceed — and the
 * extra Enter was a step with nothing to decide. The pick goes as the person's
 * words, so the conversation reads as what happened, and the stopped run's
 * work comes with it (`run::replay`), so Syn does not search again for what it
 * had already found.
 */
const { pendingIn: choicePendingIn, answer: answerChoice, refresh: refreshChoice } = useSynChoice(() => props.vaultPath);
const choiceHere = computed(() => choicePendingIn(activeConversationId.value));

/**
 * A plan of sends Syn stopped on. Answered like consent: the approval is
 * recorded, the card goes, and the work carries on in its own conversation —
 * where the approved requests are sent. See `syn::writes`.
 */
const {
  pendingIn: writesPendingIn,
  answer: answerWrites,
  error: writesError,
  answering: writesAnswering,
  refresh: refreshWrites,
} = useSynWrites(() => props.vaultPath);
const writesHere = computed(() => writesPendingIn(activeConversationId.value));

const onWrites = async (approved: string[]) => {
  const stopped = writesHere.value?.run_id;
  const id = writesHere.value?.conversation_id;
  const was = await answerWrites(approved, id);
  if (!was || !stopped || !id) return;
  const onScreen = () => activeConversationId.value === id;
  const last = activeMessages.value[activeMessages.value.length - 1];
  if (onScreen() && last?.role === 'assistant' && !last.content.trim()) activeMessages.value.pop();
  const response = await sendMessage(props.vaultPath, id, '', {
    model: selectedModel.value || undefined,
    resumeRun: stopped,
  });
  if (response) {
    if (onScreen()) activeMessages.value.push(response);
    clearStreaming(id);
  }
};

/**
 * A connector Syn drafted and stopped on. Approved (or not) on the card, then
 * the work carries on as after a plan. See `connector::authoring`.
 */
const {
  pendingIn: connectorPendingIn,
  answer: answerConnector,
  error: connectorError,
  answering: connectorAnswering,
  refresh: refreshConnector,
} = useSynConnectorProposal(() => props.vaultPath);
const connectorHere = computed(() => connectorPendingIn(activeConversationId.value));

const onConnector = async (approved: boolean) => {
  const stopped = connectorHere.value?.run_id;
  const id = connectorHere.value?.conversation_id;
  const was = await answerConnector(approved, id);
  if (!was || !stopped || !id) return;
  const onScreen = () => activeConversationId.value === id;
  const last = activeMessages.value[activeMessages.value.length - 1];
  if (onScreen() && last?.role === 'assistant' && !last.content.trim()) activeMessages.value.pop();
  const response = await sendMessage(props.vaultPath, id, '', {
    model: selectedModel.value || undefined,
    resumeRun: stopped,
  });
  if (response) {
    if (onScreen()) activeMessages.value.push(response);
    clearStreaming(id);
  }
};

// Questions asked while this screen was not looking — by a routine, before a
// restart — are read back from the runs on disk whenever it comes back, so the
// card is there to answer. See `useSynConsent`.
onActivated(() => {
  // A conversation may have come back from the Trash, or by sync, while away.
  void loadConversations();
  void refreshConsent();
  void refreshChoice();
  void refreshWrites();
  void refreshConnector();
});

// Both sentences come from the locale. They are written into the person's own
// box, as though they had typed them, so they have to be in the language they
// type in — and in a neutral voice, since whatever register they use with Syn
// is theirs to choose, not the app's.
const onChoice = async (nodeId: string) => {
  // Read before answering, which clears the card — as `onConsent` does.
  const stopped = choiceHere.value?.run_id;
  const id = choiceHere.value?.conversation_id;
  const named = await answerChoice(nodeId, id);
  if (!named || !stopped || !id) return;
  const said = t('syn.prefill_choice', { title: named });
  const onScreen = () => activeConversationId.value === id;

  const last = activeMessages.value[activeMessages.value.length - 1];
  if (onScreen() && last?.role === 'assistant' && !last.content.trim()) activeMessages.value.pop();
  if (onScreen()) {
    activeMessages.value.push({ id: crypto.randomUUID(), role: 'user', content: said, timestamp: new Date().toISOString() });
  }

  const response = await sendMessage(props.vaultPath, id, said, {
    model: selectedModel.value || undefined,
    resumeRun: stopped,
  });
  if (response) {
    if (onScreen()) activeMessages.value.push(response);
    // Put away whether or not it landed on screen: the answer is saved with
    // its conversation, and is there when somebody goes back to it.
    clearStreaming(id);
  }
};
const trySkill = (name: string) => {
  chatPanel.value?.prefill(t('syn.prefill_skill', { name }));
};

const props = defineProps<{
  vaultPath: string;
}>();

const emit = defineEmits(['open-node']);
const { t } = useI18n();
const ns = useNodeService();

const handleOpenSource = (source: { id: string; title: string; node_type: string }) => {
  // A page Syn read, not a node. It opens where every clicked link opens —
  // the computer's browser by default, or the pane beside the app if that is
  // the person's setting — because the chip and a link in the answer above it
  // look identical to whoever clicks them. See `followLink`.
  //
  // `web` is not a real node type: nothing in the vault carries it and no
  // scanner will ever see one. It exists so this chip can tell "open my note"
  // from "open that page", which are different acts behind the same control.
  if (source.node_type === WEB_SOURCE) {
    void followLink(source.id);
    return;
  }

  const route = routeForNode(source.node_type, source.id);
  if (!route) {
    logger.warn(`MessagesApp: no app owns node type '${source.node_type}' (${source.id})`);
    return;
  }
  emit('open-node', source.id, route);
};

/**
 * A diagram, opened beside the conversation with its boxes loose.
 *
 * The board is written to the vault first and the pane edits that — not a
 * copy of it. So the thing being dragged is the same thing the Whiteboard app
 * opens from the button in the pane's header, and closing the pane loses
 * nothing.
 */
const arrangedBoard = ref<KeptBoard | null>(null);

const handleArrange = async (svg: string, title: string) => {
  try {
    arrangedBoard.value = await keepAsBoard(props.vaultPath, svg, title);
  } catch (e) {
    logger.error('MessagesApp: could not turn the diagram into a board', e as string);
  }
};

/**
 * A board the answer showed, opened beside the conversation.
 *
 * The same pane the arranging button opens, on a board that already exists in
 * the vault — nothing is written, because nothing new was made.
 */
const handleOpenBoard = (board: KeptBoard) => {
  arrangedBoard.value = board;
};

const handleNotificationAction = (notification: any) => {
  const targetId = notification.content?.metadata?.target_id;
  if (!targetId) return;

  // A routine's result points at its conversation, which is here rather than
  // in another app. See `commands::syn::run_routine`.
  if (notification.content?.metadata?.target_type === 'syn_conversation') {
    void handleSelect({ kind: 'conversation', id: targetId });
    return;
  }

  // `target_type` is written by `chat_engine.rs`. Notifications already sitting
  // in the vault from before it was have only the id, so the path stands in —
  // a task lives under `Tasks/`. What this must not do is fall back to `note`,
  // which is what sent every task and event reminder into the note editor.
  const route = routeForNode(notification.content?.metadata?.target_type, targetId);
  if (!route) {
    logger.warn(`MessagesApp: notification points at '${targetId}' with no usable type`);
    return;
  }
  emit('open-node', targetId, route);
};

// Composables
const {
  streamingContent,
  isStreaming,
  toolCalls,
  tempo,
  plan,
  progress,
  error: chatError,
  show: showTurn,
  isRunning,
  sendMessage,
  stopGeneration,
  clearStreaming,
} = useSynChat();

const {
  models,
  status,
  selectedModel,
  selectDefaultModel,
  pullingModel,
  pullProgress,
  pullError,
  checkStatus,
  fetchModels,
  pullModel,
  formatModelSize,
  startPolling,
  stopPolling,
  startHealthCheck,
  stopHealthCheck,
  cleanup: cleanupModels,
} = useSynModels();

// State
/**
 * What the pane is showing.
 *
 * A tagged union rather than one id string. It used to be `activeChatId`, whose
 * only possible values were `'syn-main'` and `null` — and when threads arrived
 * they had to be told apart from a conversation by the shape of the id, which
 * is the kind of rule that works until somebody names something inconveniently.
 */
const selection = ref<Selection>(null);
const activeMessages = ref<SynMessage[]>([]);
const notifications = ref<any[]>([]);
/**
 * Syn's settings are a tab of the app's Settings. Every button here that used
 * to open a drawer of its own opens that tab.
 */
const { openSettings } = useSettings();
const openSynSettings = () => openSettings('syn');

/**
 * Which provider Syn is using, so "cannot reach it" can name it.
 *
 * The header said "Offline" and the banner said "Ollama disconnected" whoever
 * the provider was — someone on Gemini was told to go and start Ollama. Read
 * from the same settings file `useSynEnabled` reads.
 */
const synProvider = ref<SynProviderId>('ollama');
const loadProvider = async () => {
  try {
    const saved = await invoke<{ provider?: SynProviderId } | null>('syn_get_settings', { vaultPath: props.vaultPath });
    synProvider.value = saved?.provider ?? 'ollama';
  } catch (e) {
    logger.warn('[Syn] Could not read which provider is in use', e);
  }
};
const providerName = computed(() => ({
  ollama: 'Ollama',
  open_ai_compat: t('syn.provider_openai'),
  gemini: t('syn.provider_gemini'),
  anthropic: t('syn.provider_anthropic'),
}[synProvider.value] ?? 'Ollama'));
/**
 * Whether the provider has answered at least once. Until it has, the header
 * says it is looking rather than that it is offline, and no banner or setup
 * card claims a failure nobody has seen yet.
 */
const statusKnown = ref(false);
/** Ollama cannot run on a phone; the setup card says so there. */
const { isMobileOS } = usePlatform();
/** A key pasted on the setup card: connect again, then open a conversation to
 *  talk in — the first run ends where it was going. */
const onKeyConnected = async () => {
  await retryConnection();
  if (status.value.connected) await createConversation();
};
const retryConnection = async () => {
  // A key pasted on the setup card may have changed the provider.
  await loadProvider();
  await checkStatus(props.vaultPath);
  if (status.value.connected) {
    stopPolling();
    await fetchModels(props.vaultPath);
    startHealthCheck(props.vaultPath);
  }
};
/**
 * The panel that shows what Syn actually did, and what it was actually told.
 *
 * Beside Settings rather than inside it: settings are what you change, and this
 * is what you read when a change did not do what you expected.
 */
const showInspector = ref(false);
/** The inspector reads what a run did: Syn's workings, for whoever asked. */
const developer = useSynDeveloper();
/** A run to open the inspector on, when something named one. */
const inspectorRun = ref<string | null>(null);
const { waitingCount: runsWaiting, working: runsWorking } = useSynActivity(() => props.vaultPath);

/** From the activity screen: that run's transcript, in the inspector. */
const inspectRun = (id: string) => {
  inspectorTab.value = null;
  inspectorHighlight.value = null;
  inspectorRun.value = id;
  showInspector.value = true;
};
const loading = ref(true);

const isMobile = ref(window.innerWidth < 768);

// The hardcoded Syn conversation ID for the backend
const conversations = ref<SynConversation[]>([]);

const activeModelName = computed(() => {
  if (!selectedModel.value) return '';
  const model = models.value.find(m => m.name === selectedModel.value);
  return model ? model.name : selectedModel.value;
});

// Contacts list
/** How many notifications have not been read, for the badge. */
const unreadNotifications = computed(() => notifications.value.filter(n => !n.read_receipt).length);

/** The conversation open right now, if one is. */
const activeConversationId = computed(() =>
  selection.value?.kind === 'conversation' ? selection.value.id : null,
);

// The turn on screen is the open conversation's. Moving to another one only
// changes which turn is shown; the one left behind carries on, and is still
// running when somebody comes back to it.
watch(activeConversationId, (id) => showTurn(id), { immediate: true });

const activeConversationTitle = computed(
  () => conversations.value.find(c => c.id === activeConversationId.value)?.title ?? 'Syn',
);

// Load a specific conversation from backend
const loadConversation = async (id: string) => {
  try {
    const full = await invoke<SynConversationFull>('syn_get_conversation', { vaultPath: props.vaultPath, conversationId: id });
    activeMessages.value = full.messages;
    // The model this conversation last used — but only if the provider in use
    // still has it.
    //
    // Copied across unconditionally, opening one old OpenAI conversation after
    // switching to Gemini put `gpt-5.6-luna` back in the header, and the next
    // message — in that conversation or a new one — asked Gemini for it: a
    // 404 on the first question, which is exactly how the first Gemini
    // conversation in this vault began. The backend already ignores a pin
    // from another provider; this screen was putting it straight back.
    //
    // Judged by the list, as `fetchModels` does. An empty list is models not
    // loaded yet, and `fetchModels` chooses again once they are.
    const pinned = full.meta.model;
    if (pinned && (models.value.length === 0 || models.value.some(m => m.name === pinned))) {
      selectedModel.value = pinned;
    } else {
      // Not used yet, or used a model that is gone: the vault's default, not
      // whatever the conversation open before this one happened to use.
      selectDefaultModel();
    }
  } catch (e) {
    logger.error('[Syn] Failed to load conversation', e);
    activeMessages.value = [];
  }
};

/**
 * Mark the notifications read, having actually opened them.
 *
 * It used to happen on entering the app, so a glance at a conversation cleared
 * a badge for cards nobody had seen.
 */
const markNotificationsRead = async () => {
  if (!unreadNotifications.value) return;
  try {
    await invoke('mark_chat_read', { vaultPath: props.vaultPath });
    await fetchNotifications();
  } catch (e) {
    logger.error('[Messages] Failed to mark notifications read', e);
  }
};

const fetchNotifications = async () => {
  try {
    const history = await invoke<any[]>('get_chat_history', { vaultPath: props.vaultPath });
    notifications.value = history;
  } catch (e) {
    logger.error('[Messages] Failed to fetch notifications', e);
  }
};

/**
 * Every conversation in the vault, not just the first one.
 *
 * This used to read `list[0]` and stop, which made the rest unreachable — and
 * the ask bar creates a fresh conversation every time it opens, so "the rest"
 * grew by one on most days. One conversation with no way to start another is
 * also one that grows without end.
 */
const loadConversations = async () => {
  try {
    conversations.value = await invoke<SynConversation[]>('syn_list_conversations', {
      vaultPath: props.vaultPath,
    });
  } catch (e) {
    logger.error('[Syn] Failed to list conversations', e);
  }
};

/** Start one and open it. */
const createConversation = async (): Promise<string | null> => {
  try {
    const conv = await invoke<SynConversation>('syn_create_conversation', {
      vaultPath: props.vaultPath,
      title: t('syn.new_conversation_title'),
    });
    conversations.value = [conv, ...conversations.value];
    activeMessages.value = [];
    selectDefaultModel();
    selection.value = { kind: 'conversation', id: conv.id };
    return conv.id;
  } catch (e) {
    logger.error('[Syn] Failed to create conversation', e);
    return null;
  }
};

/**
 * Remove one.
 *
 * The transcript of the run behind it stays in `Syn/runs/` either way, so what
 * this deletes is the conversation and not the record of what Syn did.
 */
/**
 * Rename one.
 *
 * Titles are generated from the first exchange, which is a good guess and not
 * always the right name for it afterwards.
 */
const renameConversation = async (id: string, title: string) => {
  try {
    await invoke('syn_rename_conversation', {
      vaultPath: props.vaultPath,
      conversationId: id,
      title,
    });
    conversations.value = conversations.value.map(c => (c.id === id ? { ...c, title } : c));
  } catch (e) {
    logger.error('[Syn] Failed to rename conversation', e);
  }
};

/**
 * Throws when the removal fails, so the undo that called it can put the
 * conversation back and say so. It used to swallow the error, which left the
 * conversation gone from the list and still on disk.
 */
const reallyDeleteConversation = async (id: string) => {
  try {
    await invoke('syn_delete_conversation', { vaultPath: props.vaultPath, conversationId: id });
  } catch (e) {
    logger.error('[Syn] Failed to delete conversation', e);
    throw e;
  }
  conversations.value = conversations.value.filter(c => c.id !== id);
  if (activeConversationId.value === id) {
    selection.value = null;
    activeMessages.value = [];
  }
};

// Send message
// ─── While Syn works ─────────────────────────────────────────
/** Words that could not go to a working run, to send once it has finished. */
const sendWhenDone = ref<Record<string, string[]>>({});

/** Typed while Syn works: handed to that run at its next round, shown at once.
 *  If none took it — the work had just finished — sent as the next message. */
const onSteer = async (text: string) => {
  const id = activeConversationId.value;
  if (!id) return;
  activeMessages.value.push({ id: crypto.randomUUID(), role: 'user', content: text, timestamp: new Date().toISOString() });
  let taken = false;
  try {
    taken = await invoke<boolean>('syn_steer', { conversationId: id, text });
  } catch (e) {
    logger.warn('[Syn] Could not hand words to the running work', e);
  }
  if (!taken) {
    activeMessages.value.pop();
    if (isRunning(id)) sendWhenDone.value = { ...sendWhenDone.value, [id]: [...(sendWhenDone.value[id] ?? []), text] };
    else await handleSendMessage(text);
  }
};

/** Send what waited for the work in a conversation to finish, in order. */
const flushWhenDone = async (id: string) => {
  const queued = sendWhenDone.value[id] ?? [];
  if (!queued.length) return;
  const { [id]: _sent, ...rest } = sendWhenDone.value;
  sendWhenDone.value = rest;
  for (const text of queued) await handleSendMessage(text);
};

// Said too late for any round: the backend hands it back, to go next.
void listen<{ conversation_id?: string | null; texts: string[] }>('syn-steer-unread', (event) => {
  const id = event.payload?.conversation_id;
  if (!id || !event.payload.texts?.length) return;
  // Already on screen from `onSteer`; it goes again as its own turn.
  if (id === activeConversationId.value) {
    const said = new Set(event.payload.texts);
    activeMessages.value = activeMessages.value.filter((m) => !(m.role === 'user' && said.has(m.content) && !m.model));
  }
  sendWhenDone.value = { ...sendWhenDone.value, [id]: [...(sendWhenDone.value[id] ?? []), ...event.payload.texts] };
  if (!isRunning(id)) void flushWhenDone(id);
}).catch((e) => logger.warn('[Syn] Could not listen for words sent late', e));

// Syn ticked, moved or cancelled a task after an answer (`syn::upkeep`). The
// line is already in the conversation file; this puts it on screen now rather
// than the next time the conversation is opened.
void listen<{ conversation_id?: string | null; message: SynMessage }>('syn-upkeep', (event) => {
  const { conversation_id: id, message } = event.payload ?? {};
  if (!id || !message || id !== activeConversationId.value) return;
  if (activeMessages.value.some((m) => m.id === message.id)) return;
  activeMessages.value.push(message);
}).catch((e) => logger.warn('[Syn] Could not listen for task upkeep', e));

/** The work here that stopped short and can be carried on. */
const continuable = ref<{ run_id: string; why: 'ceiling' | 'interrupted'; ceiling?: string | null } | null>(null);
const refreshContinuable = async (id: string | null) => {
  continuable.value = null;
  if (!id) return;
  try {
    continuable.value = await invoke<typeof continuable.value>('syn_continuable', { vaultPath: props.vaultPath, conversationId: id });
  } catch (e) {
    logger.warn('[Syn] Could not tell whether the work can be carried on', e);
  }
};

/** Carry it on: a fresh allowance, from where it stopped (`run::replay`). */
const onCarryOn = async () => {
  const id = activeConversationId.value;
  const stopped = continuable.value?.run_id;
  if (!id || !stopped || isRunning(id)) return;
  continuable.value = null;
  const words = t('syn.carry_on_message');
  activeMessages.value.push({ id: crypto.randomUUID(), role: 'user', content: words, timestamp: new Date().toISOString() });
  const response = await sendMessage(props.vaultPath, id, words, { model: selectedModel.value || undefined, resumeRun: stopped });
  if (response) {
    if (activeConversationId.value === id) activeMessages.value.push(response);
    clearStreaming(id);
  }
  await refreshContinuable(activeConversationId.value);
};

// When the open conversation's work finishes: what waited goes, and whether it
// stopped short is asked again. Asked too on opening a conversation.
watch(
  () => [activeConversationId.value, isRunning(activeConversationId.value)] as const,
  async ([id, running], previous) => {
    if (!id) return;
    const [wasId, wasRunning] = previous ?? [null, false];
    if (id !== wasId) {
      await refreshContinuable(id);
      return;
    }
    if (wasRunning && !running) {
      await refreshContinuable(id);
      await flushWhenDone(id);
    }
  },
  { immediate: true },
);

const handleSendMessage = async (text: string, images?: string[], replacing?: string, planOnly?: boolean) => {
  // Typing into an empty screen starts a conversation rather than refusing.
  let id = activeConversationId.value;
  if (!id) id = await createConversation();
  if (!id) return;
  // One turn per conversation at a time. The composer already refuses while
  // this conversation's run is going; this is the same rule for every other
  // way in — a plan approved, an answer regenerated.
  if (isRunning(id)) return;

  // Indentation, blank lines and repeated lines are kept: they are what makes
  // pasted code, YAML or a nested list mean anything. See `composerText.ts`.
  const cleanText = tidyComposerText(text);

  if (!cleanText && !images?.length) return;

  const userMessage: SynMessage = {
    id: crypto.randomUUID(),
    role: 'user',
    content: cleanText,
    timestamp: new Date().toISOString(),
    images: images,
  };
  activeMessages.value.push(userMessage);

  // Whether the answer lands on screen — the same question `onConsent` asks.
  // Somebody may have opened another conversation while this one was
  // answering, and an answer pushed onto the screen then lands in *that*
  // conversation's list.
  const onScreen = () => activeConversationId.value === id;

  const response = await sendMessage(props.vaultPath, id, cleanText, {
    model: selectedModel.value || undefined,
    images,
    replacing,
    planOnly,
  });

  if (response) {
    if (onScreen()) activeMessages.value.push(response);
    clearStreaming(id);
    // The title is generated from the first exchange, and the count changed.
    await loadConversations();
  }
};

/**
 * Open or close the browsing pane beside the conversation.
 *
 * The person's way in to `syn::pane`; Syn opens it too, when `browse` reads a
 * page during a run (`syn::browser`). The share it reports is what `App.vue` uses to make room:
 * the app draws itself narrower, because on macOS the app's own webview cannot
 * be moved out of the way. See `shared/syn/pane`.
 */
const paneOpen = computed(() => paneShare.value > 0);
// The same door as every link: a pane where there is room for one, the
// person's own browser where there is not — which on a phone is always.
const togglePane = () => (paneOpen.value ? closePane() : openBeside(SOMEWHERE_TO_START));

/**
 * A sidebar somebody can pull.
 *
 * Through the shared composable rather than a fourth implementation of
 * dragging an edge — Notes lifted it out, Things uses it, and this was the one
 * app left with a hard-coded `w-[320px]`. That is the whole reason it was also
 * the one app whose layout would not stretch.
 *
 * 320 to start, which is where it has always sat, so nothing moves until
 * somebody pulls it.
 */
const sidebar = useSidebarResize({ left: { initial: 320, min: 240, max: 560 } });

/**
 * Tell the browsing pane how much room this sidebar is taking.
 *
 * Without it the pane's floor measured the whole app webview and called it the
 * conversation — so the edge could be dragged straight over the conversation
 * and only stopped when it reached this sidebar. See `shared/syn/pane`.
 *
 * Reported while this app is on screen and given back when it is not: the panel
 * is kept alive behind `<keep-alive>`, so `onDeactivated` is what "not showing"
 * looks like here, and `onUnmounted` would never fire.
 */
/**
 * Whether the list of conversations is on screen.
 *
 * It is a third of the window, and reading a long answer — or arranging a
 * board beside one — is the moment somebody wants that third back. Remembered,
 * because a panel that reappears on every restart is a panel nobody trusts
 * closing.
 *
 * Desktop only: below `md` the list *is* the screen, and the way back to it is
 * the back button that is already there.
 */
const SIDEBAR_KEY = 'syn.conversations.shown';
const sidebarShown = ref(localStorage.getItem(SIDEBAR_KEY) !== 'no');
const roomForSidebar = computed(() => (sidebarShown.value ? sidebar.leftWidth.value : 0));
const toggleSidebar = () => {
  sidebarShown.value = !sidebarShown.value;
  try {
    localStorage.setItem(SIDEBAR_KEY, sidebarShown.value ? 'yes' : 'no');
  } catch {
    // A browser with storage switched off still gets the toggle, just not the
    // memory of it.
  }
};

/**
 * Whether the conversation takes the whole width of the window.
 *
 * The reading column is 64rem, which suits prose and leaves boards, tables
 * and pictures smaller than they need be on a wide screen, with the space
 * beside them empty. Prose keeps its own measure either way (`.prose > p` in
 * MessageBubble), so widening only gives room to what can use it.
 * Remembered, like the sidebar.
 */
const WIDE_KEY = 'syn.chat.wide';
const wideChat = ref(localStorage.getItem(WIDE_KEY) === 'yes');
const toggleWide = () => {
  wideChat.value = !wideChat.value;
  try {
    localStorage.setItem(WIDE_KEY, wideChat.value ? 'yes' : 'no');
  } catch {
    // Storage switched off: the toggle still works for this session.
  }
};

watch([roomForSidebar, isMobile], ([width, mobile]) => {
  sidebarRoom.value = mobile ? 0 : width;
}, { immediate: true });

onActivated(() => { sidebarRoom.value = isMobile.value ? 0 : roomForSidebar.value; });
onDeactivated(() => { sidebarRoom.value = 0; });

onMounted(() => {
  window.addEventListener('mousemove', sidebar.onMouseMove);
  window.addEventListener('mouseup', sidebar.onMouseUp);
});
onUnmounted(() => {
  window.removeEventListener('mousemove', sidebar.onMouseMove);
  window.removeEventListener('mouseup', sidebar.onMouseUp);
});

const handlePullModel = async (name: string) => {
  await pullModel(name, props.vaultPath);
};

const refresh = async () => {
  await checkStatus(props.vaultPath);
  if (status.value.connected) {
    await fetchModels(props.vaultPath);
  }
  await loadConversations();
  await fetchNotifications();
};

/**
 * Ask the same question again.
 *
 * Both halves of the exchange come off the screen, not only the answer:
 * `handleSendMessage` puts the question back, as the newest turn, which is
 * where the backend writes it too. Taking only the answer away left the
 * question on screen twice, one above the other.
 *
 * The file does the same: `replacing` names the answer being redone, and the
 * backend drops that exchange and everything after it before writing the
 * question again. Without it the stored conversation kept both, so the
 * question showed twice after a reload and the model was sent the answer it
 * was asked to replace. Everything after the pair goes here too, so the
 * screen and the file agree.
 */
const handleRegenerate = async (messageId: string) => {
  if (!activeConversationId.value || isRunning(activeConversationId.value)) return;
  const msgIndex = activeMessages.value.findIndex(m => m.id === messageId);
  if (msgIndex <= 0) return;
  const userMsg = activeMessages.value[msgIndex - 1];
  if (userMsg.role !== 'user') return;

  activeMessages.value.splice(msgIndex - 1);
  await handleSendMessage(userMsg.content, userMsg.images, messageId);
};

const handleExportConversation = async () => {
  const id = activeConversationId.value;
  if (!id) return;
  try {
    const markdown = await invoke<string>('syn_export_conversation', {
      vaultPath: props.vaultPath,
      conversationId: id,
    });
    await navigator.clipboard.writeText(markdown);
  } catch (e) {
    logger.error('[Syn] Failed to export conversation', e);
  }
};

/**
 * Whether Syn is switched on for this vault.
 *
 * The screen reads it so it can say *why* the composer is gone; the backend is
 * what actually refuses. See `useSynEnabled`.
 */
const { enabled: synEnabled, refresh: refreshEnabled } = useSynEnabled(() => props.vaultPath);

const handleSettingsSaved = async () => {
  await refreshEnabled();
  await loadProvider();
  await checkStatus(props.vaultPath);
  statusKnown.value = true;
  if (status.value.connected) {
    await fetchModels(props.vaultPath);
    // A default just saved is the one to use now, unless this conversation
    // has already been answered by another — that pin is its own choice.
    if (activeMessages.value.length === 0) selectDefaultModel();
    startHealthCheck(props.vaultPath);
  } else {
    startPolling(props.vaultPath);
  }
};

/**
 * Open whatever was clicked, whichever of the three kinds it is.
 *
 * Loading is per kind: a conversation is read from disk, a thread is already in
 * hand, and opening the notifications marks them read.
 */
const handleSelect = async (next: Selection) => {
  // The instructions and routines are tabs of the Syn page now; anything
  // that still names them lands there.
  if (next?.kind === 'instructions') next = { kind: 'syn', tab: 'how' };
  else if (next?.kind === 'routines') next = { kind: 'syn', tab: 'routines' };
  selection.value = next;
  if (next?.kind === 'conversation') {
    await loadConversation(next.id);
  } else if (next?.kind === 'notifications') {
    await markNotificationsRead();
  }
};

// ─── The work that is open ──────────────────────────────────

const { threads, stats: threadStats, footing: footingTally, load: loadThreads, open: startThread, move: moveThread } =
  useThreads(() => props.vaultPath);

const activeThread = computed(() =>
  selection.value?.kind === 'thread'
    ? threads.value.find((t) => t.id === (selection.value as { id: string }).id)
    : undefined,
);

/**
 * Start one, or open the one that name already belongs to.
 *
 * The same rule the ask bar follows. Pressing this twice with one name left a
 * vault holding `General.md`, `General (1).md` and `General (2).md`, only one
 * of them with anything in it.
 */
const handleStartThread = async (title: string) => {
  const existing = threads.value.find(
    (t) =>
      t.state !== 'closed' &&
      t.title.trim().localeCompare(title, undefined, { sensitivity: 'accent' }) === 0,
  );
  if (existing) {
    selection.value = { kind: 'thread', id: existing.id };
    return;
  }
  const id = await startThread(title);
  if (id) selection.value = { kind: 'thread', id };
};

/**
 * Finish a thread, or pick it up again.
 *
 * `closed` is a state and not a delete: the file stays, Nexus still finds it,
 * and the folded section in the sidebar is there so that closing one by mistake
 * does not mean going to Things to undo it. Reopening restores it to `resting`
 * — nobody's move — because whose turn it was is a fact about a week ago.
 */
const closeThread = async (id: string) => {
  const thread = threads.value.find(t => t.id === id);
  await moveThread(id, 'closed', thread?.waiting_for ?? undefined);
};

const reopenThread = async (id: string) => {
  const thread = threads.value.find(t => t.id === id);
  await moveThread(id, 'resting', thread?.waiting_for ?? undefined);
};

/**
 * Rename a thread — the frontmatter title, not the file.
 *
 * `renameNode` moves the file, and a thread's id *is* its path: it travels into
 * `Focus.thread`, into whatever the ask bar is holding, and across the IPC call
 * with the next question. Moving the file under those would leave references
 * that resolve to nothing — and `thread::get` answers `None` quietly, so the
 * failure would be Syn silently losing the thread rather than saying anything.
 *
 * The vault already treats the frontmatter title as the name: notes here are
 * files named by uuid. A filename that no longer matches its title is normal;
 * an id that points nowhere is not.
 */
const renameThread = async (id: string, title: string) => {
  const thread = threads.value.find(t => t.id === id);
  if (!thread || !title.trim()) return;
  try {
    await ns.writeNode({
      relPath: id,
      nodeType: 'syn_thread',
      title: title.trim(),
      properties: {
        state: thread.state,
        ...(thread.waiting_for ? { waiting_for: thread.waiting_for } : {}),
      },
      content: thread.body,
    });
    await loadThreads();
  } catch (e) {
    logger.error('[Syn] Failed to rename the thread', e);
  }
};

/**
 * Put a thread in the trash — once its undo window has closed.
 *
 * Distinct from closing, and the distinction is the point: **closed** means the
 * work finished, and **deleted** means the thread should not have existed. Only
 * closing was offered, so three threads created by accident were filed as
 * finished work — people press the button that is there.
 *
 * `trash_node_file`, so it is recoverable, like every other node this app
 * removes.
 */
const reallyDeleteThread = async (id: string) => {
  try {
    await ns.trashNode({ relPath: id });
  } catch (e) {
    // Thrown on, so the undo that called this puts the thread back and says so.
    logger.error('[Syn] Failed to trash the thread', e);
    throw e;
  }
  if (selection.value?.kind === 'thread' && selection.value.id === id) selection.value = null;
  // The trash is done; a reload that fails is not the delete failing.
  try {
    await loadThreads();
  } catch (e) {
    logger.error('[Syn] Trashed the thread but could not reload the list', e);
  }
};

/**
 * A conversation and a thread are deleted the same way, the way everything
 * else in the app is: the row leaves the list at once, the real removal waits
 * out the undo window, and the app-wide "Ask before deleting" is the only
 * question in front of it. Both then go to the Trash for 30 days: a thread by
 * `trash_node_file` like every other node, a conversation with the runs it
 * made beside it (`trash_conversation`). Nothing is written inside the window,
 * so the undo is a cancelled timer and never a race against sync.
 */
// One undo for both: a second delete commits the first, as everywhere else.
// No `onError`: a failure puts the row back and the shared "Couldn't delete"
// notice says so.
const deleteUndo = useUndoableAction();
/** Threads waiting out their undo window: off the list, still on disk. */
const heldThreadIds = ref(new Set<string>());
const visibleThreads = computed(() =>
  heldThreadIds.value.size ? threads.value.filter(th => !heldThreadIds.value.has(th.id)) : threads.value,
);
const holdThread = (id: string, held: boolean) => {
  const next = new Set(heldThreadIds.value);
  if (held) next.add(id); else next.delete(id);
  heldThreadIds.value = next;
};

/** Conversations waiting out their undo window: off the list, still on disk. */
const heldConversationIds = ref(new Set<string>());
const visibleConversations = computed(() =>
  heldConversationIds.value.size
    ? conversations.value.filter(c => !heldConversationIds.value.has(c.id))
    : conversations.value,
);
const holdConversation = (id: string, held: boolean) => {
  const next = new Set(heldConversationIds.value);
  if (held) next.add(id); else next.delete(id);
  heldConversationIds.value = next;
};

const askDeleteConversation = async (id: string) => {
  const conv = conversations.value.find(c => c.id === id);
  if (!conv) return;
  // The backend names every conversation on creation, so a blank one means a
  // rename cleared it. Falling back to the default name keeps the question
  // and the toast from talking about `""`.
  const title = conv.title?.trim() || t('syn.new_conversation_title');
  if (!(await confirmDelete({ name: title }))) return;
  const wasOpen = activeConversationId.value === id;
  holdConversation(id, true);
  if (wasOpen) {
    selection.value = null;
    activeMessages.value = [];
  }
  await deleteUndo.run(
    t('common.deleted_item', { name: title }),
    async () => {
      try {
        await reallyDeleteConversation(id);
      } finally {
        holdConversation(id, false);
      }
    },
    () => {
      holdConversation(id, false);
      if (wasOpen && !selection.value) void handleSelect({ kind: 'conversation', id });
    },
  );
};

const askDeleteThread = async (id: string) => {
  const thread = threads.value.find(t => t.id === id);
  if (!thread) return;
  if (!(await confirmDelete({ name: thread.title }))) return;
  const wasOpen = selection.value?.kind === 'thread' && selection.value.id === id;
  holdThread(id, true);
  if (wasOpen) selection.value = null;
  await deleteUndo.run(
    t('common.deleted_item', { name: thread.title }),
    async () => {
      try {
        await reallyDeleteThread(id);
      } finally {
        holdThread(id, false);
      }
    },
    () => {
      holdThread(id, false);
      if (wasOpen && !selection.value) selection.value = { kind: 'thread', id };
    },
  );
};

const handleMoveThread = async (state: ThreadState, waitingFor: string | undefined) => {
  if (!activeThread.value) return;
  await moveThread(activeThread.value.id, state, waitingFor);
};

/** The way in from Nexus and from Things. */
const openThread = async (id: string) => {
  if (!threads.value.length) await loadThreads();
  selection.value = { kind: 'thread', id };
};

/** Ask Syn inside this thread — the ask bar belongs to `App.vue`. */
const askInThread = (id: string) => {
  window.dispatchEvent(new CustomEvent('syn-ask-in-thread', { detail: { id } }));
};

watch(() => status.value.connected, (connected, wasConnected) => {
  if (connected && !wasConnected) {
    stopPolling();
    startHealthCheck(props.vaultPath);
  } else if (!connected && wasConnected) {
    stopHealthCheck();
    startPolling(props.vaultPath);
  }
});

// ─── Keys, size, and what outlives the screen ───────────────
//
// Registered here, in setup, and not inside `onMounted`. The resize and key
// listeners and their `onUnmounted` used to sit after the first `await` in the
// mount block, and a lifecycle hook registered after an `await` belongs to no
// component — Vue drops it with a warning. So nothing was ever removed, and
// every remount added another set, and another model poll.

const handleResize = () => {
  isMobile.value = window.innerWidth < 768;
};

/** Whether this screen is the one showing. It is kept alive when it is not. */
let showing = true;
onActivated(() => { showing = true; });
onDeactivated(() => { showing = false; });

/**
 * Escape, pressed inside this app.
 *
 * On the app's own root rather than on `window`. On `window` it heard Escape
 * from every other app — closing a dialog in Notes stopped a run here, since
 * this screen stays alive behind `<keep-alive>`. Something that already
 * answered the key — a dialog, a dropdown, the conversation panel stopping the
 * run itself — marks it handled, and is left to have handled it.
 */
const handleKeydown = (e: KeyboardEvent) => {
  if (!showing || e.key !== 'Escape' || e.defaultPrevented || e.isComposing) return;
  // The inspector closes on Escape itself.
  if (showInspector.value) return;
  if (isStreaming.value) {
    e.preventDefault();
    void stopGeneration();
  }
};

let unmounted = false;
// Saved in the app's Settings, which is not in this component's tree: the
// provider, the model list and whether Syn is on may all have changed.
const onSynSettingsSaved = () => { void handleSettingsSaved(); };
onMounted(() => {
  window.addEventListener('resize', handleResize);
  window.addEventListener(SETTINGS_SAVED, onSynSettingsSaved);
});
onUnmounted(() => {
  unmounted = true;
  window.removeEventListener('resize', handleResize);
  window.removeEventListener(SETTINGS_SAVED, onSynSettingsSaved);
  cleanupModels();
});

onMounted(async () => {
  loading.value = true;
  try {
    // The vault first, and only the vault. Conversations and notifications are
    // files on this machine; everything the screen needs to draw is here.
    await loadConversations();
    await fetchNotifications();
    await loadThreads();

    // Land on the most recent conversation, which is what this screen used to
    // do by having only one. Not on a phone, where the sidebar is the screen.
    if (!isMobile.value && conversations.value.length) {
      await handleSelect({ kind: 'conversation', id: conversations.value[0].id });
    }
  } catch (e) {
    logger.error('[Syn] Failed to initialize', e);
  } finally {
    loading.value = false;
  }

  // Reaching the provider is deliberately *not* awaited before the screen is
  // shown, and deliberately not inside the block above.
  //
  // It used to be first, and the whole app hung behind it: `list_models` was
  // built on the generation client, which waits five minutes, so an endpoint
  // that accepted the connection and went quiet left Messages showing a
  // spinner and "No chat selected" with nothing clickable. The Rust side was
  // idle and a Web Inspector timeline of that state was empty — the main
  // thread was not busy, it was waiting on an IPC call that had not come back.
  //
  // The timeout is fixed too, in `catalogue_client`. The ordering is the part
  // that matters: whether the network answers is not a precondition for
  // reading your own conversations.
  void (async () => {
    try {
      await loadProvider();
      await checkStatus(props.vaultPath);
      statusKnown.value = true;
      // Gone while the provider was answering: a poll started now would have
      // nobody left to stop it.
      if (unmounted) return;
      if (status.value.connected) {
        await fetchModels(props.vaultPath);
        startHealthCheck(props.vaultPath);
      } else {
        startPolling(props.vaultPath);
      }
    } catch (e) {
      logger.error('[Syn] Could not reach the provider', e);
    } finally {
      statusKnown.value = true;
    }
  })();
});

/**
 * Show one conversation, named by its backend id.
 *
 * The way in from the ask bar: an exchange started over a note continues here,
 * in the screen built for a conversation. Without this the bar would be a dead
 * end — the exchange is saved either way, and being unable to reach a saved
 * thing is worse than not saving it.
 */
const openConversation = async (id: string) => {
  if (!conversations.value.some(c => c.id === id)) await loadConversations();
  await handleSelect({ kind: 'conversation', id });
};

/**
 * Open what Syn remembers, or what it knows how to do.
 *
 * The way in from `syn::notice`, and the reason those notices can now carry a
 * link at all: `syn_memory` and `syn_skill` had no route, so a card saying *"I
 * am holding two contradictory things about you"* arrived with nowhere to go
 * and look. Half of noticing pointed at nothing.
 *
 * It opens the Syn page on the list it belongs to — the same lists the
 * inspector shows, so there is still one place to read memories.
 */
const openSynItem = (tab: 'memory' | 'skills', id: string) => {
  void handleSelect({ kind: 'syn', tab, highlight: id });
};

const inspectorTab = ref<'memory' | 'skills' | null>(null);
const inspectorHighlight = ref<string | null>(null);

defineExpose({ refresh, fetchNotifications, openConversation, openThread, openSynItem });
</script>

<template>
  <div
    class="flex-1 w-full h-full flex bg-gray-50 dark:bg-[#0f1115] text-text dark:text-text-dark relative overflow-hidden"
    @keydown="handleKeydown"
  >
    
    <!-- Sidebar -->
    <div
        class="flex-shrink-0 h-full border-r border-border dark:border-border-dark z-20 relative overflow-hidden"
        :class="[isMobile ? (selection ? 'hidden' : 'w-full') : '', sidebar.isDraggingLeft.value ? '' : 'transition-[width] duration-300']"
        :style="isMobile ? undefined : { width: `${roomForSidebar}px` }"
        :inert="!isMobile && !sidebarShown"
    >
        <!--
          The edge, draggable, the same way Notes and Things have always been.
          This app was the only one where the sidebar was a hard 320px, which is
          why it was the only one that would not stretch.

          Wider than the border it sits on: a hairline target is a target people
          miss. Desktop only — below `md` the sidebar is the whole screen and
          there is no second pane to take width from.
        -->
        <div
          v-if="!isMobile"
          class="hidden md:block absolute top-0 right-0 w-1.5 h-full z-10
                 cursor-col-resize opacity-0 hover:opacity-100 transition-opacity
                 hover:bg-black/10 dark:hover:bg-white/10"
          @mousedown.stop="sidebar.startDragLeft($event)"
        ></div>
        <ChatSidebar
            :threads="visibleThreads"
            :conversations="visibleConversations"
            :selection="selection"
            :unread="unreadNotifications"
            :waiting="runsWaiting"
            :working="runsWorking"
            :stats="threadStats"
            :footing="footingTally"
            :online="status.connected"
            @select="handleSelect"
            @start-thread="handleStartThread"
            @close-thread="closeThread"
            @reopen-thread="reopenThread"
            @rename-thread="renameThread"
            @delete-thread="askDeleteThread"
            @new-conversation="createConversation"
            @delete-conversation="askDeleteConversation"
            @rename-conversation="renameConversation"
        />
    </div>

    <!-- Main Chat Area -->
    <div 
        class="flex-1 flex flex-col min-w-0 h-full bg-white dark:bg-[#15161a] transition-all duration-300"
        :class="[isMobile ? (selection ? 'w-full block' : 'hidden') : 'block']"
    >
        <!-- Header for Chat -->
        <div class="h-14 border-b border-border dark:border-border-dark flex items-center justify-between px-4 flex-shrink-0 bg-surface dark:bg-surface-dark shadow-sm">
            <!-- Left: Back button (mobile) + Contact info -->
            <div class="flex items-center gap-3">
                <button v-if="isMobile" @click="selection = null" class="p-1.5 -ml-2 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 text-gray-500 dark:text-gray-400 cursor-pointer" :aria-label="t('syn.back_to_list')">
                    <ChevronLeft class="w-5 h-5" />
                </button>

                <!-- The conversation list, out of the way and back again. -->
                <button
                    v-else
                    @click="toggleSidebar"
                    class="p-1.5 -ml-2 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 text-gray-500 dark:text-gray-400 cursor-pointer"
                    :title="sidebarShown ? t('syn.hide_conversations') : t('syn.show_conversations')"
                    :aria-label="sidebarShown ? t('syn.hide_conversations') : t('syn.show_conversations')"
                    :aria-expanded="sidebarShown"
                >
                    <PanelLeftClose v-if="sidebarShown" class="w-4 h-4" />
                    <PanelLeftOpen v-else class="w-4 h-4" />
                </button>
                
                <template v-if="selection?.kind === 'conversation'">
                    <div class="w-8 h-8 rounded-xl overflow-hidden shadow-sm ring-1 ring-accent/30 dark:ring-accent-dark/30 flex-shrink-0 relative">
                        <img :src="synAvatar" alt="Syn" class="w-full h-full object-cover" />
                        <div v-if="status.connected" class="absolute -bottom-0.5 -right-0.5 w-2.5 h-2.5 bg-green-500 rounded-full border-2 border-surface dark:border-surface-dark"></div>
                    </div>
                    <div class="flex flex-col justify-center min-w-0">
                        <span class="text-sm font-semibold tracking-tight text-gray-900 dark:text-white leading-tight truncate">{{ activeConversationTitle }}</span>
                        <div class="flex items-center gap-1.5 text-xs text-gray-500 dark:text-gray-400">
                           <span v-if="status.connected" class="text-green-700 dark:text-green-400 font-medium">{{ t('syn.status_connected') }}</span>
                           <span v-else-if="!statusKnown" class="text-gray-500 dark:text-gray-400">{{ t('syn.status_checking') }}</span>
                           <span v-else class="text-amber-600 dark:text-amber-400">{{ t('syn.status_unreachable', { provider: providerName }) }}</span>
                           
                           <template v-if="status.connected">
                              <span class="text-gray-500 dark:text-gray-400" aria-hidden="true">·</span>
                              <span class="truncate">{{ activeModelName }}</span>
                           </template>
                        </div>
                    </div>
                </template>
                <template v-else-if="activeThread">
                    <GitBranch class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <div class="flex flex-col justify-center min-w-0">
                        <span class="text-sm font-semibold tracking-tight text-gray-900 dark:text-white leading-tight truncate">
                            {{ activeThread.title }}
                        </span>
                        <span class="text-xs text-gray-500 dark:text-gray-400">
                            {{ t(`syn.thread_state_${activeThread.state}`) }}
                        </span>
                    </div>
                </template>
                <template v-else-if="selection?.kind === 'instructions'">
                    <ScrollText class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <span class="text-sm font-semibold text-gray-900 dark:text-white">{{ t('syn.settings_instructions') }}</span>
                </template>
                <template v-else-if="selection?.kind === 'routines'">
                    <CalendarClock class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <span class="text-sm font-semibold text-gray-900 dark:text-white">{{ t('syn.routines') }}</span>
                </template>
                <template v-else-if="selection?.kind === 'syn'">
                    <CalendarClock class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <span class="text-sm font-semibold text-gray-900 dark:text-white">{{ t('syn.hub_title') }}</span>
                </template>
                <template v-else-if="selection?.kind === 'activity'">
                    <Activity class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <span class="text-sm font-semibold text-gray-900 dark:text-white">{{ t('syn.activity') }}</span>
                </template>
                <template v-else-if="selection?.kind === 'notifications'">
                    <Bell class="w-5 h-5 text-gray-500 dark:text-gray-400 flex-shrink-0" />
                    <span class="text-sm font-semibold text-gray-900 dark:text-white">{{ t('syn.notifications') }}</span>
                </template>
                <template v-else-if="!selection">
                    <span class="font-medium text-gray-500 dark:text-gray-400">{{ t('syn.nothing_selected') }}</span>
                </template>
            </div>

            <!-- Right: Actions -->
            <div class="flex items-center gap-1.5" v-if="selection?.kind === 'conversation'">
                
                <!-- Here, not only in settings: the model can be changed per
                     conversation, and where the words go changes with it. -->
                <ModelTier compact :vault-path="vaultPath" :model="selectedModel" />
                <ModelSelector
                  v-if="status.connected && models.length > 0"
                  v-model="selectedModel"
                  :models="models"
                  :format-size="formatModelSize"
                  :pulling-model="pullingModel"
                  :pull-progress="pullProgress"
                  :pull-error="pullError"
                  :can-pull-models="status.supports_model_management !== false"
                  @pull-model="handlePullModel"
                />

                <!-- Desktop only: below `md` the column is the screen already. -->
                <button
                  v-if="selection?.kind === 'conversation'"
                  @click="toggleWide"
                  class="hidden md:inline-flex p-1.5 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 transition-colors cursor-pointer"
                  :class="wideChat
                    ? 'text-accent dark:text-accent-dark bg-accent/10'
                    : 'text-gray-500 dark:text-gray-400'"
                  :title="wideChat ? t('syn.chat_narrow') : t('syn.chat_wide')"
                  :aria-label="wideChat ? t('syn.chat_narrow') : t('syn.chat_wide')"
                  :aria-pressed="wideChat"
                >
                  <FoldHorizontal v-if="wideChat" class="w-4 h-4" />
                  <UnfoldHorizontal v-else class="w-4 h-4" />
                </button>

                <button
                  v-if="activeMessages.length > 0"
                  @click="handleExportConversation"
                  class="p-1.5 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 text-gray-500 dark:text-gray-400 transition-colors cursor-pointer"
                  :title="$t('syn.export')"
                  :aria-label="$t('syn.export')"
                >
                  <Download class="w-4 h-4" />
                </button>

                <!-- The gate for `syn::pane`. Here rather than in devtools
                     because the person who has to answer *does it hold when you
                     resize the window* is the person looking at the screen, and
                     making them paste an invoke to find out puts the friction on
                     the wrong side. See docs/syn/conversation.md §6. -->
                <button
                  @click="togglePane"
                  class="p-1.5 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 transition-colors cursor-pointer"
                  :class="paneOpen
                    ? 'text-accent dark:text-accent-dark bg-accent/10'
                    : 'text-gray-500 dark:text-gray-400'"
                  :title="paneOpen ? t('syn.pane_close') : t('syn.pane_open')"
                  :aria-label="paneOpen ? t('syn.pane_close') : t('syn.pane_open')"
                >
                  <Globe class="w-4 h-4" />
                </button>

                <button
                  v-if="developer"
                  @click="showInspector = !showInspector"
                  class="p-1.5 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 text-gray-500 dark:text-gray-400 transition-colors cursor-pointer"
                  :title="$t('syn.inspector')"
                  :aria-label="$t('syn.inspector')"
                >
                  <ScrollText class="w-4 h-4" />
                </button>

                <button
                  @click="openSynSettings"
                  class="p-1.5 rounded-lg hover:bg-gray-100 dark:hover:bg-white/5 text-gray-500 dark:text-gray-400 transition-colors cursor-pointer"
                  :title="t('syn.settings')"
                  :aria-label="t('syn.settings')"
                >
                  <Settings class="w-4 h-4" />
                </button>
            </div>
        </div>

        <!-- Chat Panel -->
        <div class="flex-1 flex min-h-0 overflow-hidden relative">
            
            <div v-if="loading" class="absolute inset-0 flex items-center justify-center bg-white/50 dark:bg-[#15161a]/50 z-10 backdrop-blur-sm">
                <Loader2 class="w-8 h-8 text-accent dark:text-accent-dark animate-spin" />
            </div>

            <!-- Switched off, and saying so where the composer used to be.
                 Above the conversation branch on purpose: the screen still
                 opens, the threads and the transcript are still readable, and
                 the only thing missing is the part that would have been
                 refused. A blank screen or a red error would both be lies
                 about a choice somebody made. -->
            <div
              v-if="!synEnabled"
              class="flex-1 flex flex-col items-center justify-center text-center px-8"
            >
                <div class="w-16 h-16 rounded-3xl bg-gray-100 dark:bg-gray-800 flex items-center justify-center mb-4">
                    <PowerOff class="w-8 h-8 text-gray-500 dark:text-gray-400" />
                </div>
                <p class="text-sm font-medium text-gray-600 dark:text-gray-300">{{ t('syn.syn_off_title') }}</p>
                <p class="mt-2 text-[12px] max-w-sm text-gray-500 dark:text-gray-400 leading-relaxed">
                    {{ t('syn.syn_off_body') }}
                </p>
                <button
                  @click="openSynSettings"
                  class="mt-4 btn-primary"
                >
                    {{ t('syn.syn_off_turn_on') }}
                </button>
            </div>
            <template v-else-if="selection?.kind === 'conversation'">
                <ChatPanel
                  ref="chatPanel"
                  :wide="wideChat"
                  :messages="activeMessages"
                  :streaming-content="streamingContent"
                  :is-streaming="isStreaming"
                  :tool-calls="toolCalls"
                  :tempo="tempo"
                  :plan="plan"
                  :progress="progress"
                  :vault-path="vaultPath"
                  :connection-lost="statusKnown && !status.connected"
                  :provider-name="providerName"
                  :local-provider="synProvider === 'ollama'"
                  :on-phone="isMobileOS"
                  @open-settings="openSynSettings"
                  @retry="retryConnection"
                  :chat-error="chatError"
                  :consent-ask="consentHere?.ask ?? null"
                  :conversation-id="activeConversationId"
                  :writes-plan="writesHere?.plan ?? null"
                  :writes-busy="writesAnswering"
                  :writes-error="writesHere ? writesError : null"
                  :connector-ask="connectorHere?.connector ?? null"
                  :connector-busy="connectorAnswering"
                  :connector-error="connectorHere ? connectorError : null"
                  :choice-ask="choiceHere?.choice ?? null"
                  :consent-busy="consentAnswering"
                  :consent-error="consentHere ? consentError : null"
                  @send="(text, images, planOnly) => handleSendMessage(text, images, undefined, planOnly)"
                  @steer="onSteer"
                  @carry-on="onCarryOn"
                  :continuable="continuable"
                  @approve-plan="handleSendMessage(t('syn.plan_go_message'))"
                  @stop="stopGeneration()"
                  @open-source="handleOpenSource"
                  @arrange="handleArrange"
                  @open-board="handleOpenBoard"
                  @regenerate="handleRegenerate"
                  @notification-action="handleNotificationAction"
                  @consent="onConsent"
                  @writes="onWrites"
                  @connector="onConnector"
                  @choice="onChoice"
                />
            </template>
            <!-- A thread: the other kind of thing this sidebar lists. -->
            <ThreadPanel
              v-else-if="activeThread"
              :thread="activeThread"
              :usage="threadStats?.per_thread[activeThread.id]"
              @move="handleMoveThread"
              @saved="loadThreads"
              @ask="askInThread"
            />
            <!-- How the two of them work together. A screen, because the file
                 it edits was created to stop this being a settings field and
                 for a while it was still only reachable as one. -->
            <InstructionsPanel
              v-else-if="selection?.kind === 'instructions'"
              :vault-path="vaultPath"
            />
            <RoutinesPanel
              v-else-if="selection?.kind === 'routines'"
              :vault-path="vaultPath"
              @open-conversation="(id) => handleSelect({ kind: 'conversation', id })"
            />
            <SynHub
              v-else-if="selection?.kind === 'syn'"
              :vault-path="vaultPath"
              :tab="selection.tab ?? null"
              :highlight="selection.highlight ?? null"
              @open-conversation="(id) => handleSelect({ kind: 'conversation', id })"
              @open-settings="openSynSettings"
            />
            <ActivityPanel
              v-else-if="selection?.kind === 'activity'"
              :vault-path="vaultPath"
              @open-conversation="(id) => handleSelect({ kind: 'conversation', id })"
              @inspect-run="inspectRun"
            />
            <!-- Notifications, gathered. Reading a month of them no longer means
                 scrolling a month of conversation. -->
            <div v-else-if="selection?.kind === 'notifications'" class="flex-1 overflow-y-auto p-4 space-y-3">
                <p v-if="!notifications.length" class="text-center text-[13px] text-gray-500 dark:text-gray-400 py-10">
                    {{ t('syn.no_notifications') }}
                </p>
                <NotificationCard
                    v-for="n in notifications"
                    :key="n.id"
                    :notification="n"
                    @action="handleNotificationAction"
                />
            </div>
            <template v-else>
                <!-- A first run with nothing to answer with: the way to fix
                     that comes before the invitation to pick a conversation. -->
                <div v-if="statusKnown && !status.connected" class="flex-1 flex items-center justify-center overflow-y-auto px-4 py-8">
                    <SynSetupCard
                        :local="synProvider === 'ollama'"
                        :provider-name="providerName"
                        :on-phone="isMobileOS"
                        :vault-path="vaultPath"
                        @open-settings="openSynSettings"
                        @retry="retryConnection"
                        @connected="onKeyConnected"
                    />
                </div>
                <div v-else class="flex-1 flex flex-col items-center justify-center text-gray-500 dark:text-gray-400 px-8 text-center">
                    <div class="w-16 h-16 rounded-3xl bg-gray-100 dark:bg-gray-800 flex items-center justify-center mb-4">
                        <Zap class="w-8 h-8 text-gray-500 dark:text-gray-400" aria-hidden="true" />
                    </div>
                    <p class="text-sm">{{ t('syn.pick_something') }}</p>
                    <p v-if="!visibleThreads.length" class="mt-3 text-[12px] max-w-sm">{{ t('threads.empty_body') }}</p>
                </div>
            </template>
        </div>
    </div>

    <!-- Beside the conversation, in the row rather than over it: the picture is
         being arranged against what the answer said. A sibling of the whole
         conversation column, not of the transcript inside it — put one level
         in, it lands in a `flex-col` and squeezes the conversation to nothing,
         which is what it did. -->
    <BoardPane
      v-if="arrangedBoard"
      :vault-path="props.vaultPath"
      :board="arrangedBoard"
      @close="arrangedBoard = null"
      @open="emit('open-node', arrangedBoard!.id, 'whiteboard')"
    />

    <!-- What Syn did, and what it was told -->
    <RunInspector
      v-if="showInspector"
      :vault-path="props.vaultPath"
      :initial-tab="inspectorTab"
      :highlight="inspectorHighlight"
      :initial-run="inspectorRun"
      @close="showInspector = false; inspectorTab = null; inspectorHighlight = null; inspectorRun = null"
      @use="trySkill"
    />

    <UndoToast :show="deleteUndo.show.value" :restart-key="deleteUndo.key.value"
      :message="deleteUndo.message.value" :undo-label="t('common.undo')"
      :seconds="deleteUndo.seconds" :hint="t('common.in_trash_hint')" @undo="deleteUndo.undo"
      @pause="deleteUndo.pause" @resume="deleteUndo.resume" />

  </div>
</template>
