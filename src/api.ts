// Typisierte Wrapper um die Rust-Kommandos. Die Oberfläche greift nie selbst auf das Netzwerk zu.
import { invoke } from "@tauri-apps/api/core";
import type {
  AccentColors,
  Account,
  AccountInput,
  AppErrorPayload,
  AppInfo,
  AttachmentRef,
  CalendarEvent,
  CalendarEventDetail,
  CalendarInfo,
  DavConnectResult,
  ContactDetail,
  ContactFields,
  ContactSummary,
  Draft,
  EventInput,
  ExchangeInput,
  Folder,
  GoogleOAuthStatus,
  MessageDetail,
  MessagePage,
  MessageSummary,
  ProviderPreset,
  RenderedHtml,
  SendResult,
  SearchResult,
  SnoozedMessage,
  LocalCounts,
  AttachmentEntry,
  AttachmentKind,
  Newsletter,
  Rule,
  RuleInput,
  Identity,
  IdentityInput,
  Favorite,
  PrivacyReport,
} from "./types";
import type { ListFilter, SortKey } from "./view";

/** Sortierung und Filter für die lokale Nachrichtenabfrage im Rust-Kern. */
export interface ListQuery {
  sort: SortKey;
  descending: boolean;
  filter: ListFilter;
}

export function errorMessage(e: unknown): string {
  if (e && typeof e === "object" && "message" in e) {
    return String((e as AppErrorPayload).message);
  }
  if (typeof e === "string") return e;
  return "Unbekannter Fehler.";
}

export function errorKind(e: unknown): string | null {
  if (e && typeof e === "object" && "kind" in e) return String((e as AppErrorPayload).kind);
  return null;
}

export const api = {
  appInfo: () => invoke<AppInfo>("get_app_info"),
  accentColors: () => invoke<AccentColors>("get_accent_colors"),
  setWindowTheme: (theme: "light" | "dark" | "system") => invoke<void>("set_window_theme", { theme }),
  openExternalLink: (url: string) => invoke<void>("open_external_link", { url }),

  listProviders: () => invoke<ProviderPreset[]>("list_providers"),
  detectProvider: (email: string) => invoke<string | null>("detect_provider", { email }),
  googleOAuthStatus: () => invoke<GoogleOAuthStatus>("google_oauth_status"),
  configureGoogleOAuth: (clientId: string, clientSecret: string | null) =>
    invoke<GoogleOAuthStatus>("configure_google_oauth", { clientId, clientSecret }),
  googleSignIn: (email: string) => invoke<string>("google_sign_in", { email }),
  addAccount: (input: AccountInput) => invoke<Account>("add_account", { input }),
  listAccounts: () => invoke<Account[]>("list_accounts"),
  removeAccount: (accountId: number) => invoke<void>("remove_account", { accountId }),

  listFolders: (accountId: number) => invoke<Folder[]>("list_folders", { accountId }),
  syncAccount: (accountId: number) => invoke<void>("sync_account", { accountId }),
  syncFolder: (folderId: number, older = false) => invoke<void>("sync_folder", { folderId, older }),
  /** Legt einen Ordner auf dem Server an; liefert die lokale ID des neuen Ordners. */
  createFolder: (accountId: number, parentFolderId: number | null, name: string) =>
    invoke<number | null>("create_folder", { accountId, parentFolderId, name }),

  listMessages: (folderId: number, offset: number, limit: number, view: ListQuery) =>
    invoke<MessagePage>("list_messages", { folderId, offset, limit, view }),
  searchMessages: (query: string, accountId: number | null, folderId: number | null, view: ListQuery) =>
    invoke<SearchResult>("search_messages", { query, accountId, folderId, view }),
  getMessage: (messageId: number) => invoke<MessageDetail>("get_message", { messageId }),
  renderHtml: (messageId: number, allowRemote: boolean) =>
    invoke<RenderedHtml>("render_message_html", { messageId, allowRemote }),
  setSeen: (messageIds: number[], seen: boolean) => invoke<void>("set_seen", { messageIds, seen }),
  setFlagged: (messageIds: number[], flagged: boolean) => invoke<void>("set_flagged", { messageIds, flagged }),
  moveMessages: (messageIds: number[], targetFolderId: number) =>
    invoke<void>("move_messages", { messageIds, targetFolderId }),
  deleteMessages: (messageIds: number[], permanent: boolean) =>
    invoke<void>("delete_messages", { messageIds, permanent }),
  saveAttachment: (messageId: number, index: number, filename: string | null = null) =>
    invoke<string | null>("save_attachment", { messageId, index, filename }),

  pickAttachments: () => invoke<AttachmentRef[]>("pick_attachments"),
  describeAttachments: (references: string[]) => invoke<AttachmentRef[]>("describe_attachments", { references }),
  prepareCompose: (messageId: number, mode: "reply" | "reply_all" | "forward") =>
    invoke<Draft>("prepare_compose", { messageId, mode }),
  saveDraft: (draft: Draft) => invoke<number>("save_draft", { draft }),
  listDrafts: () => invoke<Draft[]>("list_drafts"),
  getDraft: (draftId: number) => invoke<Draft>("get_draft", { draftId }),
  deleteDraft: (draftId: number) => invoke<void>("delete_draft", { draftId }),
  sendMessage: (draft: Draft) => invoke<SendResult>("send_message", { draft }),

  // Exchange (lokaler Server)
  addExchangeAccount: (input: ExchangeInput) => invoke<Account>("add_exchange_account", { input }),
  listCalendars: (accountId: number) => invoke<CalendarInfo[]>("list_calendars", { accountId }),
  connectDav: (accountId: number, calendarUrl: string | null, contactsUrl: string | null) =>
    invoke<DavConnectResult>("connect_dav", { accountId, calendarUrl, contactsUrl }),
  disconnectDav: (accountId: number) => invoke<void>("disconnect_dav", { accountId }),
  listCalendarEvents: (accountId: number, start: number, end: number) =>
    invoke<CalendarEvent[]>("list_calendar_events", { accountId, start, end }),
  getCalendarEvent: (accountId: number, eventId: string) =>
    invoke<CalendarEventDetail>("get_calendar_event", { accountId, eventId }),
  saveCalendarEvent: (accountId: number, eventId: string | null, input: EventInput) =>
    invoke<string>("save_calendar_event", { accountId, eventId, input }),
  deleteCalendarEvent: (accountId: number, eventId: string, sendCancellations: boolean) =>
    invoke<void>("delete_calendar_event", { accountId, eventId, sendCancellations }),
  respondCalendarEvent: (accountId: number, eventId: string, response: "accept" | "tentative" | "decline") =>
    invoke<void>("respond_calendar_event", { accountId, eventId, response }),
  listContacts: (accountId: number) => invoke<ContactSummary[]>("list_contacts", { accountId }),
  getContact: (accountId: number, contactId: string) => invoke<ContactDetail>("get_contact", { accountId, contactId }),
  saveContact: (accountId: number, contactId: string | null, fields: ContactFields, version: string | null = null) =>
    invoke<string>("save_contact", { accountId, contactId, fields, version }),
  deleteContact: (accountId: number, contactId: string) => invoke<void>("delete_contact", { accountId, contactId }),
  searchDirectory: (accountId: number, query: string) =>
    invoke<ContactSummary[]>("search_directory", { accountId, query }),

  // Lokale Komfortfunktionen (alles auf diesem Gerät)
  snoozeMessages: (messageIds: number[], until: number | null) => invoke<void>("snooze_messages", { messageIds, until }),
  listSnoozed: () => invoke<SnoozedMessage[]>("list_snoozed"),
  localCounts: () => invoke<LocalCounts>("local_counts"),
  listAttachments: (accountId: number | null, address: string | null, text: string | null, kind: AttachmentKind | null) =>
    invoke<AttachmentEntry[]>("list_attachments", { accountId, address, text, kind }),
  listNewsletters: () => invoke<Newsletter[]>("list_newsletters"),
  setSenderState: (address: string, senderState: "mute" | "block" | "none") =>
    invoke<void>("set_sender_state", { address, senderState }),
  senderBulkAction: (address: string, action: "read" | "trash" | "archive" | "move", targetFolderId: number | null = null) =>
    invoke<number>("sender_bulk_action", { address, action, targetFolderId }),
  listRules: () => invoke<Rule[]>("list_rules"),
  addRule: (input: RuleInput) => invoke<number>("add_rule", { input }),
  setRuleEnabled: (ruleId: number, enabled: boolean) => invoke<void>("set_rule_enabled", { ruleId, enabled }),
  deleteRule: (ruleId: number) => invoke<void>("delete_rule", { ruleId }),
  applyRulesNow: (accountId: number | null) => invoke<number>("apply_rules_now", { accountId }),
  listIdentities: () => invoke<Identity[]>("list_identities"),
  saveIdentity: (input: IdentityInput) => invoke<number>("save_identity", { input }),
  deleteIdentity: (identityId: number) => invoke<void>("delete_identity", { identityId }),
  listFavorites: () => invoke<Favorite[]>("list_favorites"),
  setFavorite: (address: string, name: string, favorite: boolean) => invoke<void>("set_favorite", { address, name, favorite }),
  messagesForAddress: (address: string) => invoke<MessageSummary[]>("messages_for_address", { address }),
  privacyReport: (messageId: number) => invoke<PrivacyReport>("privacy_report", { messageId }),
};
