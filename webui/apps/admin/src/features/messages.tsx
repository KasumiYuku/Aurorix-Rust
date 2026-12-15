import { memo, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import type { ComponentProps } from 'react'
import { useSearchParams } from 'react-router'
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import Markdown from 'react-markdown'
import rehypeKatex from 'rehype-katex'
import remarkBreaks from 'remark-breaks'
import remarkGfm from 'remark-gfm'
import remarkMath from 'remark-math'
import 'katex/dist/katex.min.css'
import {
  Badge,
  Button,
  DangerNote,
  EmptyState,
  Input,
  SkeletonRows,
  Textarea,
  cn,
  useDebounced,
} from '@aurorix/webui'
import { ChevronLeft, MessageSquare, MessagesSquare, Search } from 'lucide-react'
import { PageHeader } from '../components/layout'
import { get, post, withQuery } from '../lib/api'
import { qk } from '../lib/query'
import { sceneShort, showsSenderName } from '../lib/scene'
import type {
  InboxConversation,
  InboxConversationsView,
  InboxMessage,
  InboxMessagesView,
} from '../lib/types'

const PAGE = 50
const CONV_PAGE = 200
const ROW_HEIGHT = 52
const ROW_OVERSCAN = 8

function displayName(conv: InboxConversation): string {
  return conv.name || conv.id.slice(0, 8)
}

function senderLabel(msg: InboxMessage): string {
  return msg.sender_name || msg.sender_id?.slice(0, 8) || '未知'
}

function smartClock(iso: string): string {
  const at = new Date(iso)
  if (Number.isNaN(at.getTime()) || at.getFullYear() < 2000) return ''
  const hhmm = at.toLocaleTimeString('zh-CN', {
    hour: '2-digit',
    minute: '2-digit',
    hour12: false,
  })
  const now = new Date()
  const sameDay =
    at.getFullYear() === now.getFullYear() &&
    at.getMonth() === now.getMonth() &&
    at.getDate() === now.getDate()
  if (sameDay) return hhmm
  const day = `${at.getMonth() + 1}月${at.getDate()}日`
  if (at.getFullYear() === now.getFullYear()) return `${day} ${hhmm}`
  return `${at.getFullYear()}年${day} ${hhmm}`
}

function decodeQq(raw: string): string {
  if (!raw.includes('%') && !raw.includes('+')) return raw
  try {
    return decodeURIComponent(raw.replace(/\+/g, '%20'))
  } catch {
    return raw
  }
}

function escapeLabel(text: string): string {
  return text.replace(/([\\[\]`*_~|<>#!()])/g, '\\$1')
}

function attr(tag: string, name: string): string {
  const match = tag.match(new RegExp(`\\b${name}="([^"]*)"`))
  return match ? match[1] : ''
}

function cmdLink(tag: string): string {
  const command = decodeQq(attr(tag, 'text'))
  const label = decodeQq(attr(tag, 'show')) || command
  return `[${escapeLabel(label || '指令')}](qqcmd:${encodeURIComponent(command)})`
}

function mentionLabel(id: string): string {
  return /^[0-9A-Fa-f]{16,}$/.test(id) ? '@成员' : `@${id}`
}

function normalizeQQMarkdown(raw: string): string {
  return raw
    .replace(/<qqbot-cmd-input\b[^>]*?\/?>/g, (tag) => cmdLink(tag))
    .replace(/<qqbot-cmd-enter\b[^>]*?\/?>/g, (tag) => cmdLink(tag))
    .replace(/<qqbot-at-user\b[^>]*?id="([^"]*)"[^>]*?\/?>/g, (_tag, id: string) => mentionLabel(id))
    .replace(/<qqbot-at-everyone\s*\/?>/g, '@全体成员')
    .replace(/<@!?[^>]*>/g, '')
    .replace(/@[0-9A-Fa-f]{16,}/g, '@成员')
    .replace(/(!\[[^\]]*?)\s*#\d+px\s*#\d+px\]/g, '$1]')
}

const REMARK_PLUGINS: ComponentProps<typeof Markdown>['remarkPlugins'] = [
  remarkGfm,
  remarkBreaks,
  remarkMath,
]

const REHYPE_PLUGINS: ComponentProps<typeof Markdown>['rehypePlugins'] = [
  [rehypeKatex, { throwOnError: false, strict: false, output: 'html' }],
]

const mdComponents = {
  img: (props: { src?: string; alt?: string }) => (
    <img src={props.src} alt={props.alt ?? ''} className="my-1 max-h-72 rounded object-contain" />
  ),
  a: (props: { href?: string; children?: React.ReactNode }) => {
    const href = props.href ?? ''
    if (href.startsWith('qqcmd:')) {
      return (
        <span className="text-accent" title={decodeQq(href.slice(6))}>
          {props.children}
        </span>
      )
    }
    return (
      <a href={href} target="_blank" rel="noreferrer" className="text-accent underline">
        {props.children}
      </a>
    )
  },
  h1: (props: { children?: React.ReactNode }) => (
    <div className="mb-1 text-sm font-semibold">{props.children}</div>
  ),
  h2: (props: { children?: React.ReactNode }) => (
    <div className="mb-1 text-sm font-semibold">{props.children}</div>
  ),
  h3: (props: { children?: React.ReactNode }) => (
    <div className="mb-1 text-sm font-semibold">{props.children}</div>
  ),
  code: (props: { children?: React.ReactNode }) => (
    <code className="rounded bg-paper px-1 py-0.5 font-mono text-xs">{props.children}</code>
  ),
  pre: (props: { children?: React.ReactNode }) => (
    <pre className="my-1 overflow-x-auto rounded-md bg-paper p-2 text-xs">{props.children}</pre>
  ),
  blockquote: (props: { children?: React.ReactNode }) => (
    <blockquote className="my-1 border-l-2 border-line pl-2 text-ink-faint">{props.children}</blockquote>
  ),
}

const Bubble = memo(function Bubble({ msg, showSender }: { msg: InboxMessage; showSender: boolean }) {
  const mine = msg.direction === 'out'
  return (
    <div className={cn('flex flex-col gap-1', mine ? 'items-end' : 'items-start')}>
      <div className="flex items-center gap-2 px-1 text-xs text-ink-faint">
        <span className="max-w-[180px] truncate">{mine ? '机器人' : showSender ? senderLabel(msg) : ''}</span>
        <span className="tabular-nums">{smartClock(msg.created_at)}</span>
      </div>
      <div
        className={cn(
          'max-w-[min(680px,85%)] rounded-lg px-3 py-2 text-sm leading-relaxed',
          mine ? 'bg-sunk text-ink' : 'border border-line bg-surface text-ink',
        )}
      >
        <Markdown
          remarkPlugins={REMARK_PLUGINS}
          rehypePlugins={REHYPE_PLUGINS}
          components={mdComponents}
        >
          {normalizeQQMarkdown(msg.content)}
        </Markdown>
      </div>
    </div>
  )
})

const ConversationRow = memo(function ConversationRow({
  conv,
  active,
  onSelect,
}: {
  conv: InboxConversation
  active: boolean
  onSelect: (id: string) => void
}) {
  return (
    <button
      type="button"
      onClick={() => onSelect(conv.id)}
      aria-current={active ? 'page' : undefined}
      className={cn(
        'nav-item h-full w-full flex-col items-start justify-center gap-0.5 px-2 text-left',
        active && 'bg-pressed',
      )}
    >
      <span className="flex w-full min-w-0 items-center gap-1.5">
        <Badge>{sceneShort(conv.kind)}</Badge>
        <span className="min-w-0 flex-1 truncate text-sm font-medium">{displayName(conv)}</span>
      </span>
      <span className="flex w-full min-w-0 items-center gap-2 text-xs text-ink-faint">
        <span className="min-w-0 flex-1 truncate">{conv.last_preview || '还没有消息'}</span>
        <span className="shrink-0 tabular-nums">{smartClock(conv.last_at)}</span>
      </span>
    </button>
  )
})

function useRowWindow(count: number): {
  attach: (node: HTMLDivElement | null) => void
  start: number
  end: number
} {
  const [box, setBox] = useState<HTMLDivElement | null>(null)
  const [top, setTop] = useState(0)
  const [height, setHeight] = useState(0)

  useEffect(() => {
    if (!box) return
    setHeight(box.clientHeight)
    setTop(box.scrollTop)
    let frame = 0
    const onScroll = () => {
      if (frame !== 0) return
      frame = window.requestAnimationFrame(() => {
        frame = 0
        setTop(box.scrollTop)
      })
    }
    const observer = new ResizeObserver(() => setHeight(box.clientHeight))
    observer.observe(box)
    box.addEventListener('scroll', onScroll, { passive: true })
    return () => {
      box.removeEventListener('scroll', onScroll)
      observer.disconnect()
      if (frame !== 0) window.cancelAnimationFrame(frame)
    }
  }, [box])

  const start = Math.max(0, Math.floor(top / ROW_HEIGHT) - ROW_OVERSCAN)
  const end = Math.min(count, Math.ceil((top + height) / ROW_HEIGHT) + ROW_OVERSCAN)
  return { attach: setBox, start, end }
}

export default function MessagesPage() {
  const [params, setParams] = useSearchParams()
  const active = params.get('conv') ?? ''
  const [search, setSearch] = useState('')
  const needle = useDebounced(search.trim(), 250)
  const [draft, setDraft] = useState('')
  const [older, setOlder] = useState<InboxMessage[]>([])
  const [hasMore, setHasMore] = useState(false)
  const [loadingOlder, setLoadingOlder] = useState(false)
  const [error, setError] = useState('')
  const scroller = useRef<HTMLDivElement>(null)
  const queryClient = useQueryClient()

  const conversations = useInfiniteQuery({
    queryKey: qk.inboxConversations(needle),
    queryFn: ({ pageParam }) =>
      get<InboxConversationsView>(
        withQuery('/inbox/conversations', { q: needle, offset: pageParam, limit: CONV_PAGE }),
      ),
    initialPageParam: 0,
    getNextPageParam: (last, pages) => {
      if (!last.has_more) return undefined
      return pages.reduce((count, page) => count + page.conversations.length, 0)
    },
    refetchInterval: 30_000,
  })

  const current = useQuery({
    queryKey: qk.inboxMessages(active),
    queryFn: () => get<InboxMessagesView>(withQuery('/inbox/messages', { conv: active, limit: PAGE })),
    enabled: active !== '',
  })

  const rows = useMemo(
    () => conversations.data?.pages.flatMap((page) => page.conversations) ?? [],
    [conversations.data],
  )
  const total = conversations.data?.pages[0]?.total ?? 0

  const { attach, start, end } = useRowWindow(rows.length)

  const latest = current.data?.messages ?? []
  const all = useMemo(() => [...older, ...latest], [older, latest])

  const activeConv = useMemo(() => rows.find((conv) => conv.id === active), [rows, active])
  const activeKind = activeConv?.kind ?? current.data?.messages.at(-1)?.kind
  const showSender = activeKind ? showsSenderName(activeKind) : false

  const select = useCallback(
    (id: string) => {
      setParams({ conv: id })
    },
    [setParams],
  )

  useEffect(() => {
    setOlder([])
    setHasMore(false)
    setError('')
  }, [active])

  useEffect(() => {
    if (active !== '' || rows.length === 0) return
    if (window.matchMedia('(min-width: 768px)').matches) {
      setParams({ conv: rows[0].id }, { replace: true })
    }
  }, [active, rows, setParams])

  useEffect(() => {
    if (!current.data || latest.length === 0 || older.length > 0) return
    setHasMore(current.data.has_more)
    const box = scroller.current
    if (box) box.scrollTop = box.scrollHeight
  }, [current.data, latest.length, older.length])

  const { hasNextPage, isFetchingNextPage, fetchNextPage } = conversations

  useEffect(() => {
    if (end < rows.length - 4) return
    if (!hasNextPage || isFetchingNextPage) return
    void fetchNextPage()
  }, [end, rows.length, hasNextPage, isFetchingNextPage, fetchNextPage])

  const send = useMutation({
    mutationFn: (text: string) => post<{ ok: boolean }>('/inbox/messages', { conv: active, text }),
    onSuccess: async () => {
      setDraft('')
      setError('')
      await queryClient.invalidateQueries({ queryKey: qk.inboxMessages(active) })
      await queryClient.invalidateQueries({ queryKey: ['inbox', 'conversations'] })
      const box = scroller.current
      if (box) box.scrollTop = box.scrollHeight
    },
    onError: (err) => setError(err instanceof Error ? err.message : '发送失败'),
  })

  async function loadOlder() {
    const anchor = older[0] ?? latest[0]
    if (!anchor || loadingOlder) return
    setLoadingOlder(true)
    const box = scroller.current
    const heightBefore = box?.scrollHeight ?? 0
    try {
      const view = await get<InboxMessagesView>(
        withQuery('/inbox/messages', { conv: active, before: anchor.id, limit: PAGE }),
      )
      setOlder((prev) => [...view.messages, ...prev])
      setHasMore(view.has_more)
      requestAnimationFrame(() => {
        if (box) box.scrollTop += box.scrollHeight - heightBefore
      })
    } finally {
      setLoadingOlder(false)
    }
  }

  function submit() {
    const text = draft.trim()
    if (text === '' || send.isPending) return
    send.mutate(text)
  }

  return (
    <>
      <PageHeader
        title="消息"
        description="和机器人的收发记录：左边按会话分组，右边看上下文，并以机器人身份直接回复。"
        meta={`${total} 个会话${needle !== '' ? ` · 搜索「${needle}」` : ''}${
          active !== '' ? ` · 当前 ${active.slice(0, 8)}` : ''
        }`}
      />

      <div className="grid min-h-0 flex-1 gap-4 md:grid-cols-[16rem_1fr]">
        <aside
          className={cn(
            'flex min-h-0 flex-col overflow-hidden rounded-lg border border-line bg-surface',
            active !== '' && 'hidden md:flex',
          )}
        >
          <div className="relative shrink-0 border-b border-line p-2">
            <Search
              aria-hidden
              className="pointer-events-none absolute left-3 top-1/2 size-4 -translate-y-1/2 text-ink-faint"
            />
            <Input
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              placeholder="搜索会话名或 ID"
              aria-label="搜索会话"
              className="pl-9"
            />
          </div>
          {conversations.isPending ? (
            <div className="p-2">
              <SkeletonRows rows={6} cols={1} />
            </div>
          ) : rows.length === 0 ? (
            <div className="p-2">
              <EmptyState
                icon={MessagesSquare}
                title={needle === '' ? '还没有任何会话往来' : '没有匹配的会话'}
                description={
                  needle === '' ? '有人给机器人发过消息后，这里会出现会话。' : '换个关键词，或直接搜 openid。'
                }
              />
            </div>
          ) : (
            <div
              ref={attach}
              className="relative min-h-0 flex-1 overflow-y-auto overscroll-contain p-1"
            >
              <div style={{ height: rows.length * ROW_HEIGHT }}>
                {rows.slice(start, end).map((conv, offset) => (
                  <div
                    key={conv.id}
                    style={{
                      position: 'absolute',
                      top: (start + offset) * ROW_HEIGHT,
                      left: 0,
                      right: 0,
                      height: ROW_HEIGHT,
                    }}
                  >
                    <ConversationRow conv={conv} active={conv.id === active} onSelect={select} />
                  </div>
                ))}
              </div>
            </div>
          )}
          <div className="shrink-0 border-t border-line px-2 py-1 text-xs text-ink-faint">
            {conversations.isFetchingNextPage ? '正在加载更多会话…' : `已载入 ${rows.length} / ${total}`}
          </div>
        </aside>

        <section
          className={cn(
            'flex min-h-0 min-w-0 flex-col overflow-hidden rounded-lg border border-line bg-surface',
            active === '' && 'hidden md:flex',
          )}
        >
          {active === '' ? (
            <div className="grid flex-1 place-items-center p-4">
              <EmptyState icon={MessageSquare} title="还没有选中会话" description="从左侧列表选一个会话，就能看到往来记录。" />
            </div>
          ) : (
            <>
              <header className="flex shrink-0 items-center gap-2 border-b border-line px-3 py-2">
                <Button
                  variant="ghost"
                  size="sm"
                  icon={ChevronLeft}
                  className="md:hidden"
                  onClick={() => setParams({})}
                >
                  返回
                </Button>
                <div className="min-w-0 flex-1">
                  <p className="truncate text-sm font-medium">
                    {activeConv ? displayName(activeConv) : active.slice(0, 8)}
                  </p>
                  <p className="truncate font-mono text-xs text-ink-faint">{active}</p>
                </div>
              </header>

              <div
                ref={scroller}
                className="flex min-h-0 flex-1 flex-col gap-3 overflow-y-auto overscroll-contain p-3"
              >
                {hasMore && (
                  <div className="flex justify-center">
                    <Button variant="secondary" size="sm" loading={loadingOlder} onClick={loadOlder}>
                      加载更早的消息
                    </Button>
                  </div>
                )}
                {current.isPending ? (
                  <SkeletonRows rows={4} cols={2} />
                ) : all.length === 0 ? (
                  <div className="grid flex-1 place-items-center p-4">
                    <EmptyState icon={MessageSquare} title="这里还没有消息" description="在下面发一条，或者加载更早的记录。" />
                  </div>
                ) : (
                  all.map((msg) => <Bubble key={msg.id} msg={msg} showSender={showSender} />)
                )}
              </div>

              <footer className="shrink-0 border-t border-line p-2">
                {error !== '' && <DangerNote className="mb-2">{error}</DangerNote>}
                <div className="flex items-end gap-2">
                  <Textarea
                    value={draft}
                    onChange={(event) => setDraft(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === 'Enter' && !event.shiftKey) {
                        event.preventDefault()
                        submit()
                      }
                    }}
                    rows={2}
                    aria-label="发送内容"
                    placeholder="输入内容，Enter 发送，Shift+Enter 换行；支持 markdown"
                    className="min-h-11 flex-1 resize-y"
                  />
                  <Button onClick={submit} loading={send.isPending} disabled={draft.trim() === ''}>
                    发送
                  </Button>
                </div>
              </footer>
            </>
          )}
        </section>
      </div>
    </>
  )
}
