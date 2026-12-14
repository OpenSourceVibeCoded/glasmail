export type AuthKind = "password" | "oauth_google";
export type Security = "tls" | "starttls";

export interface AppInfo {
  version: string;
  backdrop: "acrylic" | "mica" | "none";
  platform: string;
}

export interface AccentColors {
  light2: string | null;
  light1: string | null;
  base: string | null;
  dark1: string | null;
}

export interface ServerConfig {
  host: string;
  port: number;
  security: Security;
}

export interface ProviderPreset {
  id: string;
  name: string;
  domains: string[];
  imap: ServerConfig;
  smtp: ServerConfig;
  authKinds: AuthKind[];
  serverSavesSent: boolean;
  passwordLabel: string;
  help: string;
}

export interface GoogleOAuthStatus {
  configured: boolean;
  clientId: string | null;
  hasClientSecret: boolean;
}

export interface Account {
  id: number;
  email: string;
  displayName: string;
  provider: string;
  authKind: AuthKind;
  /** "imap" (IMAP/SMTP) oder "ews" (Exchange lokal) */
  kind: "imap" | "ews";
  /** Kalender verfügbar (Exchange oder verbundenes CalDAV) */
  hasCalendar: boolean;
  /** Kontakte verfügbar (Exchange oder verbundenes CardDAV) */
  hasContacts: boolean;
}

export type FolderRole = "inbox" | "sent" | "drafts" | "trash" | "junk" | "archive" | "all" | "flagged";

export interface Folder {
  id: number;
  accountId: number;
  displayName: string;
  delimiter: string | null;
  role: FolderRole | null;
  selectable: boolean;
  unread: number;
  total: number;
  lastSync: number | null;
}

export interface EmailAddr {
  name: string;
  address: string;
}

export interface MessageSummary {
  id: number;
  accountId: number;
  folderId: number;
  fromName: string;
  fromAddr: string;
  toDisplay: string;
  subject: string;
  preview: string;
  date: number;
  size: number;
  seen: boolean;
  flagged: boolean;
  answered: boolean;
  hasAttachments: boolean;
  messageId: string | null;
  inReplyTo: string | null;
  references: string | null;
}

export interface MessagePage {
  messages: MessageSummary[];
  localCount: number;
  matchingCount: number;
}

export interface AttachmentInfo {
  index: number;
  filename: string;
  mimeType: string;
  size: number;
}

export interface MessageDetail {
  id: number;
  accountId: number;
  folderId: number;
  subject: string;
  from: EmailAddr;
  to: EmailAddr[];
  cc: EmailAddr[];
  replyTo: EmailAddr[];
  date: number;
  seen: boolean;
  flagged: boolean;
  text: string | null;
  hasHtml: boolean;
  attachments: AttachmentInfo[];
  /** Abmeldeziele aus List-Unsubscribe (nur https: und mailto:) */
  unsubscribe: string[];
}

export interface RenderedHtml {
  html: string;
  blockedRemote: boolean;
}

export interface Draft {
  id?: number | null;
  accountId: number;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
  inReplyTo?: string | null;
  references?: string | null;
  replyToMessageId?: number | null;
  attachments: string[];
  updatedAt?: number;
  /** Absenderidentität; null = Hauptadresse des Kontos */
  identityId?: number | null;
}

export interface AttachmentRef {
  reference: string;
  name: string;
  size: number;
}

export interface SendResult {
  warning: string | null;
}

export interface AppErrorPayload {
  kind: string;
  message: string;
}

export interface SyncStatusEvent {
  accountId: number;
  syncing: boolean;
  error: AppErrorPayload | null;
}

export interface MailChangedEvent {
  accountId: number;
  folderId: number | null;
}

export interface SetupProgressEvent {
  step: "imap" | "smtp" | "save" | "discover" | "ews";
  state: "running" | "ok" | "error";
}

export interface ManualConfig {
  imapHost: string;
  imapPort: number;
  imapSecurity: Security;
  smtpHost: string;
  smtpPort: number;
  smtpSecurity: Security;
  username: string | null;
  saveSent: boolean;
}

export interface AccountInput {
  provider: string;
  email: string;
  displayName: string;
  password: string | null;
  oauthPendingId: string | null;
  manual: ManualConfig | null;
}

export interface ExchangeInput {
  email: string;
  displayName: string;
  username: string;
  password: string;
  server: string | null;
}

export type ResponseType = "Organizer" | "Accept" | "Tentative" | "Decline" | "NoResponseReceived" | "Unknown" | string;
export type FreeBusy = "Free" | "Tentative" | "Busy" | "OOF" | "WorkingElsewhere" | "NoData" | string;

export interface CalendarInfo {
  id: string;
  name: string;
  color: string | null;
  readOnly: boolean;
}

export interface DavConnectResult {
  calendar: boolean;
  contacts: boolean;
  calendarError: string | null;
  contactsError: string | null;
}

export interface CalendarEvent {
  id: string;
  calendarId: string;
  calendarName: string;
  color: string | null;
  canEdit: boolean;
  canRespond: boolean;
  /** Löschen entfernt die ganze Serie */
  deleteSeries: boolean;
  subject: string;
  /** Unix-Sekunden */
  start: number;
  end: number;
  allDay: boolean;
  location: string;
  organizer: string;
  isMeeting: boolean;
  isRecurring: boolean;
  isCancelled: boolean;
  myResponse: ResponseType;
  freeBusy: FreeBusy;
  isOrganizer: boolean;
}

export interface CalendarEventDetail extends CalendarEvent {
  body: string;
  required: EmailAddr[];
  optional: EmailAddr[];
  reminderSet: boolean;
  reminderMinutes: number;
  version: string | null;
  canInvite: boolean;
}

export interface EventInput {
  subject: string;
  location: string;
  start: number;
  end: number;
  allDay: boolean;
  body: string | null;
  attendees: string[];
  reminderMinutes: number | null;
  freeBusy: FreeBusy;
  calendarId: string | null;
  version: string | null;
}

export interface ContactSummary {
  id: string;
  displayName: string;
  givenName: string;
  surname: string;
  company: string;
  jobTitle: string;
  email: string;
  phone: string;
  isGroup: boolean;
  source: "mailbox" | "directory";
}

export interface ContactFields {
  givenName: string;
  surname: string;
  displayName: string;
  company: string;
  department: string;
  jobTitle: string;
  email1: string;
  email2: string;
  email3: string;
  businessPhone: string;
  mobilePhone: string;
  homePhone: string;
  street: string;
  postalCode: string;
  city: string;
  country: string;
  notes: string;
}

export interface ContactDetail extends ContactFields {
  id: string;
  isGroup: boolean;
  source: "mailbox" | "directory";
  version: string | null;
  editable: boolean;
}

// ---------------------------------------------------------------- Lokale Komfortfunktionen

export interface SearchResult {
  messages: MessageSummary[];
  /** Erkannte Deutung der Eingabe (Zeitraum, Absender, Anhang …) */
  interpretation: string[];
}

export interface SnoozedMessage extends MessageSummary {
  until: number;
}

export interface LocalCounts {
  snoozed: number;
  unindexedAttachments: number;
}

export type AttachmentKind =
  | "pdf"
  | "image"
  | "document"
  | "spreadsheet"
  | "presentation"
  | "archive"
  | "audio"
  | "video"
  | "calendar"
  | "email"
  | "other";

export interface AttachmentEntry {
  messageId: number;
  accountId: number;
  folderId: number;
  index: number;
  filename: string;
  mimeType: string;
  size: number;
  kind: AttachmentKind;
  date: number;
  fromName: string;
  fromAddr: string;
  subject: string;
}

export interface Newsletter {
  address: string;
  name: string;
  count: number;
  unread: number;
  lastDate: number;
  unsubscribe: string[];
  listId: string | null;
  muted: boolean;
  blocked: boolean;
}

export type RuleField = "from" | "to" | "subject" | "domain";
export type RuleOp = "contains" | "equals";
export type RuleAction = "read" | "flag" | "move" | "archive" | "junk" | "trash";

export interface Rule {
  id: number;
  accountId: number | null;
  kind: "rule" | "mute" | "block";
  field: RuleField;
  op: RuleOp;
  value: string;
  action: RuleAction;
  targetFolderId: number | null;
  enabled: boolean;
  createdAt: number;
}

export interface RuleInput {
  accountId: number | null;
  field: RuleField;
  op: RuleOp;
  value: string;
  action: RuleAction;
  targetFolderId: number | null;
}

export interface Identity {
  id: number;
  accountId: number;
  name: string;
  email: string;
  signature: string;
  isDefault: boolean;
}

export interface IdentityInput {
  id: number | null;
  accountId: number;
  name: string;
  email: string;
  signature: string;
  isDefault: boolean;
}

export interface Favorite {
  address: string;
  name: string;
  unread: number;
  lastDate: number | null;
}

export interface HostCount {
  host: string;
  count: number;
}

export interface PrivacyReport {
  hasHtml: boolean;
  remoteImages: number;
  imageHosts: HostCount[];
  trackers: { host: string; reason: string }[];
  links: number;
  linkHosts: HostCount[];
  suspiciousLinks: { text: string; target: string; reasons: string[] }[];
  trackingParamLinks: number;
  auth: { method: string; result: string }[];
  authServer: string | null;
  replyToDiffers: string | null;
  riskyAttachments: { filename: string; reason: string }[];
  newsletter: boolean;
}
