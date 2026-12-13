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
  step: "imap" | "smtp" | "save";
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
