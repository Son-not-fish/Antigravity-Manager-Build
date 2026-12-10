import { useEffect, useMemo, useState } from 'react';
import {
    Activity,
    AlertCircle,
    AlertTriangle,
    Check,
    CheckCircle2,
    ChevronDown,
    ChevronUp,
    Copy,
    Eye,
    EyeOff,
    Globe,
    KeyRound,
    ListChecks,
    RefreshCw,
    RotateCcw,
    Save,
    Search,
    Settings,
    Upload,
    X,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
    batchUploadSupplierAccounts,
    checkSupplierAccounts,
    getSupplierConfig,
    querySupplierAccountUsage,
    saveSupplierConfig,
    testSupplierConnection,
} from '../../services/accountService';
import {
    DEFAULT_SUPPLIER_BASE_URL,
    type Account,
    type SupplierCheckResult,
    type SupplierProgressEvent,
    type SupplierSingleUsageResult,
    type SupplierUploadResult,
} from '../../types/account';
import { isAccountAbnormal } from '../../utils/accountStatus';
import { copyToClipboard } from '../../utils/clipboard';
import { cn } from '../../utils/cn';
import { isTauri } from '../../utils/env';
import { showToast } from '../common/ToastContainer';

export type SupplierModalTab = 'upload' | 'check';

interface SupplierModalProps {
    isOpen: boolean;
    initialTab: SupplierModalTab;
    accounts: Account[];
    selectedIds: Set<string>;
    onClose: () => void;
    onRefreshAccounts: () => Promise<void>;
}



export function SupplierModal({
    isOpen,
    initialTab,
    accounts,
    selectedIds,
    onClose,
    onRefreshAccounts,
}: SupplierModalProps) {
    const { t } = useTranslation();

    const [activeTab, setActiveTab] = useState<SupplierModalTab>(initialTab);
    const [scopeMode, setScopeMode] = useState<'all' | 'selected'>('all');

    // Supplier API Configuration
    const [baseUrl, setBaseUrl] = useState(DEFAULT_SUPPLIER_BASE_URL);
    const [apiKey, setApiKey] = useState('');
    const [onConflict, setOnConflict] = useState<'update' | 'skip'>('update');
    const [savedSnapshot, setSavedSnapshot] = useState({
        base_url: DEFAULT_SUPPLIER_BASE_URL,
        api_key: '',
        on_conflict: 'update',
    });
    const [showApiKey, setShowApiKey] = useState(false);
    const [isConfigOpen, setIsConfigOpen] = useState(true);
    const [isSavingConfig, setIsSavingConfig] = useState(false);
    const [isTestingConn, setIsTestingConn] = useState(false);

    // Upload options
    const [onlyUnuploaded, setOnlyUnuploaded] = useState(true);
    const [skipAbnormal, setSkipAbnormal] = useState(false);
    const [skipIneligible, setSkipIneligible] = useState(true);
    const [checkAccessBeforeUpload, setCheckAccessBeforeUpload] = useState(false);

    // Check options
    const [verifyUsage, setVerifyUsage] = useState(false);

    // Runtime states
    const [isRunning, setIsRunning] = useState(false);
    const [progress, setProgress] = useState<SupplierProgressEvent | null>(null);
    const [uploadResult, setUploadResult] = useState<SupplierUploadResult | null>(null);
    const [checkResult, setCheckResult] = useState<SupplierCheckResult | null>(null);

    // Per-account 24h usage live probe cache
    const [probingUsageId, setProbingUsageId] = useState<string | null>(null);
    const [usageSnapshots, setUsageSnapshots] = useState<Record<string, SupplierSingleUsageResult>>({});

    // Result filters
    const [resultSearch, setResultSearch] = useState('');
    const [uploadFilter, setUploadFilter] = useState<'all' | 'success' | 'already' | 'failed'>('all');
    const [checkFilter, setCheckFilter] = useState<'all' | 'uploaded' | 'unuploaded' | 'abnormal'>('all');

    // Sync initial tab & scope whenever modal opens
    useEffect(() => {
        if (!isOpen) return;
        setActiveTab(initialTab);
        setScopeMode(selectedIds.size > 0 ? 'selected' : 'all');
        setResultSearch('');
        setUploadFilter('all');
        setCheckFilter('all');

        let cancelled = false;
        getSupplierConfig()
            .then((cfg) => {
                if (cancelled || !cfg) return;
                const resolvedUrl = (cfg.base_url || DEFAULT_SUPPLIER_BASE_URL).trim();
                const resolvedKey = (cfg.api_key || '').trim();
                const resolvedConflict = cfg.on_conflict === 'skip' ? 'skip' : 'update';
                setBaseUrl(resolvedUrl);
                setApiKey(resolvedKey);
                setOnConflict(resolvedConflict);
                setSavedSnapshot({
                    base_url: resolvedUrl,
                    api_key: resolvedKey,
                    on_conflict: resolvedConflict,
                });
                setIsConfigOpen(true);
            })
            .catch(() => {
                if (!cancelled) {
                    setIsConfigOpen(true);
                }
            });

        return () => {
            cancelled = true;
        };
    }, [isOpen, initialTab, selectedIds.size]);

    // Subscribe to backend streaming progress in Desktop Tauri mode
    useEffect(() => {
        if (!isOpen || !isTauri()) return;
        let disposed = false;
        const unlistenPromise = import('@tauri-apps/api/event').then(({ listen }) =>
            listen<SupplierProgressEvent>('accounts://supplier-progress', (event) => {
                if (disposed) return;
                setProgress(event.payload);
            })
        );
        return () => {
            disposed = true;
            void unlistenPromise.then((fn) => fn()).catch(() => {});
        };
    }, [isOpen]);

    const targetAccounts = useMemo(() => {
        if (scopeMode === 'selected' && selectedIds.size > 0) {
            return accounts.filter((a) => selectedIds.has(a.id));
        }
        return accounts;
    }, [accounts, scopeMode, selectedIds]);

    const preStats = useMemo(() => {
        let uploaded = 0;
        let unuploaded = 0;
        let pendingUpload = 0;
        for (const acc of targetAccounts) {
            const isUp = Boolean(acc.supplier_info?.uploaded);
            if (isUp) {
                uploaded += 1;
            } else {
                unuploaded += 1;
            }
            const shouldSkipUploaded = onlyUnuploaded && isUp;
            const shouldSkipAbnormal = skipAbnormal && isAccountAbnormal(acc);
            const shouldSkipIneligible =
                skipIneligible &&
                Boolean(
                    acc.antigravity_access &&
                        !acc.antigravity_access.eligible &&
                        acc.antigravity_access.status !== 'unknown'
                );
            if (!shouldSkipUploaded && !shouldSkipAbnormal && !shouldSkipIneligible) {
                pendingUpload += 1;
            }
        }
        return {
            total: targetAccounts.length,
            uploaded,
            unuploaded,
            pendingUpload,
        };
    }, [targetAccounts, onlyUnuploaded, skipAbnormal, skipIneligible]);

    const isConfigDirty =
        baseUrl.trim() !== savedSnapshot.base_url ||
        apiKey.trim() !== savedSnapshot.api_key ||
        onConflict !== savedSnapshot.on_conflict;

    const persistConfigIfNeeded = async (forceToast = false): Promise<boolean> => {
        const cleanUrl = (baseUrl || DEFAULT_SUPPLIER_BASE_URL).trim();
        const cleanKey = apiKey.trim();
        if (!cleanKey) {
            setIsConfigOpen(true);
            showToast(
                t('accounts.supplier.config_missing_key', '请先填写台子接口认证令牌 (yfp_...)'),
                'warning'
            );
            return false;
        }
        if (isConfigDirty || forceToast) {
            setIsSavingConfig(true);
            try {
                const updated = await saveSupplierConfig({
                    base_url: cleanUrl,
                    api_key: cleanKey,
                    on_conflict: onConflict,
                });
                const nextUrl = (updated.base_url || cleanUrl).trim();
                const nextKey = (updated.api_key || cleanKey).trim();
                const nextConflict = updated.on_conflict === 'skip' ? 'skip' : 'update';
                setBaseUrl(nextUrl);
                setApiKey(nextKey);
                setOnConflict(nextConflict);
                setSavedSnapshot({
                    base_url: nextUrl,
                    api_key: nextKey,
                    on_conflict: nextConflict,
                });
                if (forceToast) {
                    showToast(t('accounts.supplier.config_saved', '台子接口配置已保存'), 'success');
                }
            } catch (err) {
                showToast(`${t('common.error')}: ${err}`, 'error');
                return false;
            } finally {
                setIsSavingConfig(false);
            }
        }
        return true;
    };

    const handleSaveConfigClick = async () => {
        await persistConfigIfNeeded(true);
    };

    const handleTestConnectionClick = async () => {
        if (isTestingConn) return;
        const cleanKey = apiKey.trim();
        if (!cleanKey) {
            setIsConfigOpen(true);
            showToast(
                t('accounts.supplier.config_missing_key', '请先填写台子接口认证令牌 (yfp_...)'),
                'warning'
            );
            return;
        }
        setIsTestingConn(true);
        try {
            const res = await testSupplierConnection({
                base_url: (baseUrl || DEFAULT_SUPPLIER_BASE_URL).trim(),
                api_key: cleanKey,
                on_conflict: onConflict,
            });
            showToast(res.message, 'success');
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsTestingConn(false);
        }
    };

    const effectiveAccountIds = useMemo(() => {
        if (scopeMode === 'selected' && selectedIds.size > 0) {
            return Array.from(selectedIds);
        }
        return undefined;
    }, [scopeMode, selectedIds]);

    const handleStartBatchUpload = async (overrideAccountIds?: string[]) => {
        if (isRunning) return;
        const ok = await persistConfigIfNeeded(false);
        if (!ok) return;

        setIsRunning(true);
        setProgress(null);
        try {
            const res = await batchUploadSupplierAccounts({
                account_ids: overrideAccountIds ?? effectiveAccountIds,
                only_unuploaded: onlyUnuploaded,
                skip_abnormal: skipAbnormal,
                skip_ineligible: skipIneligible,
                check_access_before_upload: checkAccessBeforeUpload,
                sync_before_upload: onlyUnuploaded,
                on_conflict: onConflict,
                base_url: baseUrl.trim(),
                api_key: apiKey.trim(),
            });
            setUploadResult(res);
            await onRefreshAccounts();
            showToast(
                t('accounts.supplier.upload_done_toast', {
                    created: res.created,
                    updated: res.updated,
                    skipped: res.skipped + res.already_uploaded_skipped,
                    failed: res.failed,
                    defaultValue: `批量上号完成：新增 ${res.created}，更新 ${res.updated}，跳过 ${res.skipped + res.already_uploaded_skipped}，失败 ${res.failed}`,
                }),
                res.failed > 0 ? 'warning' : 'success'
            );
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsRunning(false);
            setProgress(null);
        }
    };

    const handleStartCheck = async () => {
        if (isRunning) return;
        const ok = await persistConfigIfNeeded(false);
        if (!ok) return;

        setIsRunning(true);
        setProgress(null);
        try {
            const res = await checkSupplierAccounts({
                account_ids: effectiveAccountIds,
                verify_usage: verifyUsage,
                base_url: baseUrl.trim(),
                api_key: apiKey.trim(),
            });
            setCheckResult(res);
            await onRefreshAccounts();
            showToast(
                t('accounts.supplier.check_done_toast', {
                    uploaded: res.uploaded_count,
                    unuploaded: res.unuploaded_count,
                    defaultValue: `检测完成：已上台 ${res.uploaded_count} 个，未上台 ${res.unuploaded_count} 个`,
                }),
                'success'
            );
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsRunning(false);
            setProgress(null);
        }
    };

    const handleProbeSingleUsage = async (localAccountId: string) => {
        if (probingUsageId) return;
        if (!apiKey.trim()) {
            setIsConfigOpen(true);
            showToast(
                t('accounts.supplier.config_missing_key', '请先填写台子接口认证令牌 (yfp_...)'),
                'warning'
            );
            return;
        }
        setProbingUsageId(localAccountId);
        try {
            const res = await querySupplierAccountUsage({
                account_id: localAccountId,
                range: '24h',
                base_url: baseUrl.trim(),
                api_key: apiKey.trim(),
            });
            setUsageSnapshots((prev) => ({
                ...prev,
                [localAccountId]: res,
            }));
            await onRefreshAccounts();
            if (res.uploaded) {
                showToast(
                    `${res.email} (${res.supplier_account_id}) · 24h 请求: ${res.requests_24h ?? 0}, 错误: ${res.errors_24h ?? 0}, 限流: ${res.rate_limited_24h ?? 0}`,
                    'success'
                );
            } else {
                showToast(`${res.email}: 台子返回 404（当前未在台子上）`, 'warning');
            }
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setProbingUsageId(null);
        }
    };

    const filteredUploadItems = useMemo(() => {
        if (!uploadResult) return [];
        const q = resultSearch.trim().toLowerCase();
        return uploadResult.items.filter((item) => {
            if (q) {
                const hay = `${item.email} ${item.supplier_account_id || ''} ${item.tier_id || ''} ${item.error || ''}`.toLowerCase();
                if (!hay.includes(q)) return false;
            }
            if (uploadFilter === 'success') {
                return item.result === 'created' || item.result === 'updated';
            }
            if (uploadFilter === 'already') {
                return item.result === 'already_uploaded' || item.result === 'skipped';
            }
            if (uploadFilter === 'failed') {
                return item.result === 'failed';
            }
            return true;
        });
    }, [uploadResult, resultSearch, uploadFilter]);

    const filteredCheckItems = useMemo(() => {
        if (!checkResult) return [];
        const q = resultSearch.trim().toLowerCase();
        return checkResult.items.filter((item) => {
            if (q) {
                const hay = `${item.email} ${item.supplier_account_id || ''} ${item.tier_id || ''} ${item.status || ''}`.toLowerCase();
                if (!hay.includes(q)) return false;
            }
            if (checkFilter === 'uploaded') return item.uploaded;
            if (checkFilter === 'unuploaded') return !item.uploaded;
            if (checkFilter === 'abnormal') {
                if (!item.uploaded) return false;
                if (item.disabled === true || item.schedulable === false) return true;
                const s = (item.status || '').trim().toLowerCase();
                return Boolean(s && s !== 'active' && s !== 'ok' && s !== 'healthy' && s !== 'ready');
            }
            return true;
        });
    }, [checkResult, resultSearch, checkFilter]);

    if (!isOpen) return null;

    const renderUploadStatusBadge = (result: string) => {
        switch (result) {
            case 'created':
                return (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-emerald-50 text-emerald-700 border border-emerald-200/80 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-800/50">
                        <CheckCircle2 className="w-3 h-3" />
                        {t('accounts.supplier.result_created', '新上号')}
                    </span>
                );
            case 'updated':
                return (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-blue-50 text-blue-700 border border-blue-200/80 dark:bg-blue-950/40 dark:text-blue-300 dark:border-blue-800/50">
                        <Check className="w-3 h-3" />
                        {t('accounts.supplier.result_updated', '已更新')}
                    </span>
                );
            case 'already_uploaded':
                return (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-cyan-50 text-cyan-700 border border-cyan-200/80 dark:bg-cyan-950/40 dark:text-cyan-300 dark:border-cyan-800/50">
                        <CheckCircle2 className="w-3 h-3" />
                        {t('accounts.supplier.result_already_uploaded', '已在台子')}
                    </span>
                );
            case 'skipped':
                return (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-gray-100 text-gray-600 border border-gray-200 dark:bg-white/10 dark:text-gray-300 dark:border-white/10">
                        {t('accounts.supplier.result_skipped', '已跳过')}
                    </span>
                );
            default:
                return (
                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-rose-50 text-rose-700 border border-rose-200/80 dark:bg-rose-950/40 dark:text-rose-300 dark:border-rose-800/50">
                        <AlertCircle className="w-3 h-3" />
                        {t('accounts.supplier.result_failed', '失败')}
                    </span>
                );
        }
    };

    return (
        <div
            className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 backdrop-blur-xs p-4"
            onClick={() => {
                if (!isRunning) onClose();
            }}
        >
            <div
                className="w-full max-w-4xl max-h-[88vh] flex flex-col rounded-2xl bg-white dark:bg-base-100 border border-gray-200 dark:border-base-300 shadow-2xl overflow-hidden"
                onClick={(e) => e.stopPropagation()}
            >
                {/* Header */}
                <div className="flex-none flex items-start justify-between gap-4 px-5 py-4 border-b border-gray-100 dark:border-base-200 bg-gray-50/70 dark:bg-base-200/50">
                    <div>
                        <h2 className="text-base font-bold text-gray-900 dark:text-base-content flex items-center gap-2">
                            <Globe className="w-4 h-4 text-blue-600 dark:text-blue-400" />
                            <span>{t('accounts.supplier.modal_title', '台子账号同步中心')}</span>
                        </h2>
                        <p className="text-xs text-gray-500 dark:text-gray-400 mt-0.5">
                            {t(
                                'accounts.supplier.modal_subtitle',
                                '通过 Refresh Token 批量上传未上台账号，或批量查询账号在台子上的实时状态与 24h 用量'
                            )}
                        </p>
                    </div>
                    <button
                        type="button"
                        disabled={isRunning}
                        onClick={onClose}
                        className="p-1.5 rounded-lg text-gray-400 hover:text-gray-700 dark:hover:text-gray-200 hover:bg-gray-100 dark:hover:bg-base-200 transition-colors disabled:opacity-40"
                    >
                        <X className="w-4 h-4" />
                    </button>
                </div>

                {/* Tabs + Scope Bar + Config Toggle */}
                <div className="flex-none flex flex-wrap items-center justify-between gap-2 px-5 py-2.5 border-b border-gray-100 dark:border-base-200 bg-white dark:bg-base-100">
                    <div className="flex items-center gap-1 bg-gray-100 dark:bg-base-200 p-1 rounded-xl">
                        <button
                            type="button"
                            disabled={isRunning}
                            onClick={() => setActiveTab('upload')}
                            className={cn(
                                'px-3 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition-all',
                                activeTab === 'upload'
                                    ? 'bg-white dark:bg-base-100 text-blue-600 dark:text-blue-400 shadow-xs'
                                    : 'text-gray-600 dark:text-gray-400 hover:text-gray-900 dark:hover:text-base-content'
                            )}
                        >
                            <Upload className="w-3.5 h-3.5" />
                            <span>{t('accounts.supplier.batch_upload', '批量上号')}</span>
                        </button>
                        <button
                            type="button"
                            disabled={isRunning}
                            onClick={() => setActiveTab('check')}
                            className={cn(
                                'px-3 py-1.5 rounded-lg text-xs font-semibold flex items-center gap-1.5 transition-all',
                                activeTab === 'check'
                                    ? 'bg-white dark:bg-base-100 text-cyan-600 dark:text-cyan-400 shadow-xs'
                                    : 'text-gray-600 dark:text-gray-400 hover:text-gray-900 dark:hover:text-base-content'
                            )}
                        >
                            <ListChecks className="w-3.5 h-3.5" />
                            <span>{t('accounts.supplier.check_status', '检测上号情况')}</span>
                        </button>
                    </div>

                    <div className="flex flex-wrap items-center gap-2">
                        {selectedIds.size > 0 ? (
                            <div className="inline-flex items-center rounded-lg border border-gray-200 dark:border-base-300 p-0.5 bg-gray-50 dark:bg-base-200 text-[11px]">
                                <button
                                    type="button"
                                    disabled={isRunning}
                                    onClick={() => setScopeMode('selected')}
                                    className={cn(
                                        'px-2.5 py-1 rounded-md font-medium transition-colors',
                                        scopeMode === 'selected'
                                            ? 'bg-blue-600 text-white'
                                            : 'text-gray-600 dark:text-gray-300 hover:text-gray-900'
                                    )}
                                >
                                    已选账号 ({selectedIds.size})
                                </button>
                                <button
                                    type="button"
                                    disabled={isRunning}
                                    onClick={() => setScopeMode('all')}
                                    className={cn(
                                        'px-2.5 py-1 rounded-md font-medium transition-colors',
                                        scopeMode === 'all'
                                            ? 'bg-blue-600 text-white'
                                            : 'text-gray-600 dark:text-gray-300 hover:text-gray-900'
                                    )}
                                >
                                    全部账号 ({accounts.length})
                                </button>
                            </div>
                        ) : (
                            <span className="text-xs text-gray-500 dark:text-gray-400 px-2.5 py-1 rounded-lg bg-gray-100/80 dark:bg-base-200">
                                {t('accounts.supplier.scope_all', {
                                    count: accounts.length,
                                    defaultValue: `作用范围：全部本地账号 (${accounts.length} 个)`,
                                })}
                            </span>
                        )}

                        <button
                            type="button"
                            onClick={() => setIsConfigOpen((v) => !v)}
                            className={cn(
                                'px-2.5 py-1.5 rounded-lg border text-xs font-medium flex items-center gap-1.5 transition-colors',
                                !apiKey.trim()
                                    ? 'border-amber-300 bg-amber-50 text-amber-700 dark:border-amber-700/60 dark:bg-amber-950/30 dark:text-amber-300'
                                    : 'border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 text-gray-700 dark:text-gray-200 hover:bg-gray-50 dark:hover:bg-base-200'
                            )}
                        >
                            <Settings className="w-3.5 h-3.5" />
                            <span>{t('accounts.supplier.config_title', '台子接口配置')}</span>
                            {apiKey.trim() ? (
                                <span className="w-1.5 h-1.5 rounded-full bg-emerald-500" />
                            ) : (
                                <span className="w-1.5 h-1.5 rounded-full bg-amber-500 animate-pulse" />
                            )}
                            {isConfigOpen ? (
                                <ChevronUp className="w-3.5 h-3.5 opacity-60" />
                            ) : (
                                <ChevronDown className="w-3.5 h-3.5 opacity-60" />
                            )}
                        </button>
                    </div>
                </div>

                {/* Scrollable Body */}
                <div className="flex-1 overflow-y-auto p-5 space-y-4">
                    {/* Collapsible Supplier API Config Panel */}
                    {isConfigOpen && (
                        <div className="p-4 rounded-xl border border-gray-200 dark:border-base-300 bg-gray-50/80 dark:bg-base-200/40 space-y-3">
                            <div className="grid grid-cols-1 md:grid-cols-12 gap-3">
                                <div className="md:col-span-5">
                                    <div className="flex items-center justify-between mb-1">
                                        <label className="block text-[11px] font-semibold text-gray-600 dark:text-gray-300">
                                            {t('accounts.supplier.base_url', '接口地址')}
                                        </label>
                                        {baseUrl.trim() !== DEFAULT_SUPPLIER_BASE_URL && (
                                            <button
                                                type="button"
                                                onClick={() => setBaseUrl(DEFAULT_SUPPLIER_BASE_URL)}
                                                className="text-[10px] text-blue-600 dark:text-blue-400 hover:underline inline-flex items-center gap-0.5"
                                            >
                                                <RotateCcw className="w-2.5 h-2.5" />
                                                <span>恢复默认</span>
                                            </button>
                                        )}
                                    </div>
                                    <input
                                        type="text"
                                        value={baseUrl}
                                        onChange={(e) => setBaseUrl(e.target.value)}
                                        placeholder={DEFAULT_SUPPLIER_BASE_URL}
                                        className="w-full px-3 py-1.5 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-2 focus:ring-blue-500 font-mono"
                                    />
                                </div>

                                <div className="md:col-span-5">
                                    <label className="block text-[11px] font-semibold text-gray-600 dark:text-gray-300 mb-1">
                                        {t('accounts.supplier.api_key', '认证令牌 (Bearer / X-Api-Key)')}
                                    </label>
                                    <div className="relative">
                                        <KeyRound className="w-3.5 h-3.5 text-gray-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
                                        <input
                                            type={showApiKey ? 'text' : 'password'}
                                            value={apiKey}
                                            onChange={(e) => setApiKey(e.target.value)}
                                            placeholder={t(
                                                'accounts.supplier.api_key_placeholder',
                                                '输入 yfp_... 令牌（支持直接粘贴 Bearer yfp_...）'
                                            )}
                                            className="w-full pl-8 pr-8 py-1.5 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-2 focus:ring-blue-500 font-mono"
                                        />
                                        <button
                                            type="button"
                                            onClick={() => setShowApiKey((v) => !v)}
                                            className="absolute right-2 top-1/2 -translate-y-1/2 text-gray-400 hover:text-gray-600 dark:hover:text-gray-200"
                                        >
                                            {showApiKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                                        </button>
                                    </div>
                                </div>

                                <div className="md:col-span-2">
                                    <label className="block text-[11px] font-semibold text-gray-600 dark:text-gray-300 mb-1">
                                        {t('accounts.supplier.on_conflict', '冲突策略')}
                                    </label>
                                    <select
                                        value={onConflict}
                                        onChange={(e) => setOnConflict(e.target.value === 'skip' ? 'skip' : 'update')}
                                        className="w-full px-2.5 py-1.5 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-2 focus:ring-blue-500"
                                    >
                                        <option value="update">{t('accounts.supplier.conflict_update', '覆盖更新 (update)')}</option>
                                        <option value="skip">{t('accounts.supplier.conflict_skip', '跳过已存在 (skip)')}</option>
                                    </select>
                                </div>
                            </div>

                            <div className="flex flex-wrap items-center justify-between gap-2 pt-1">
                                <span className="text-[11px] text-gray-500 dark:text-gray-400 font-mono truncate">
                                    当前地址: {baseUrl.trim() || DEFAULT_SUPPLIER_BASE_URL}
                                </span>
                                <div className="flex items-center gap-2 shrink-0">
                                    <button
                                        type="button"
                                        disabled={isTestingConn || isSavingConfig || isRunning}
                                        onClick={handleTestConnectionClick}
                                        className="px-3 py-1.5 rounded-lg border border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 hover:bg-gray-50 dark:hover:bg-base-200 text-gray-700 dark:text-gray-200 text-xs font-medium flex items-center gap-1.5 transition-colors disabled:opacity-50"
                                    >
                                        {isTestingConn ? (
                                            <RefreshCw className="w-3.5 h-3.5 animate-spin text-cyan-600" />
                                        ) : (
                                            <Activity className="w-3.5 h-3.5 text-cyan-600" />
                                        )}
                                        <span>测试连接</span>
                                    </button>
                                    <button
                                        type="button"
                                        disabled={isSavingConfig || isRunning}
                                        onClick={handleSaveConfigClick}
                                        className="px-3 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-700 text-white text-xs font-medium flex items-center gap-1.5 transition-colors disabled:opacity-50"
                                    >
                                        <Save className="w-3.5 h-3.5" />
                                        <span>{t('accounts.supplier.save_config', '保存配置')}</span>
                                    </button>
                                </div>
                            </div>
                        </div>
                    )}

                    {/* Overview Stat Cards */}
                    <div className="grid grid-cols-3 gap-3">
                        <div className="p-3 rounded-xl border border-gray-200/80 dark:border-base-300 bg-white dark:bg-base-100">
                            <div className="text-[11px] text-gray-500 dark:text-gray-400">
                                {t('accounts.supplier.stat_total', '候选账号')}
                            </div>
                            <div className="text-xl font-bold text-gray-900 dark:text-base-content font-mono mt-0.5">
                                {preStats.total}
                            </div>
                        </div>
                        <div className="p-3 rounded-xl border border-cyan-200/70 dark:border-cyan-800/40 bg-cyan-50/40 dark:bg-cyan-950/20">
                            <div className="text-[11px] text-cyan-700 dark:text-cyan-300">
                                {t('accounts.supplier.stat_uploaded', '已上台子')}
                            </div>
                            <div className="text-xl font-bold text-cyan-700 dark:text-cyan-300 font-mono mt-0.5">
                                {preStats.uploaded}
                            </div>
                        </div>
                        <div className="p-3 rounded-xl border border-amber-200/70 dark:border-amber-800/40 bg-amber-50/40 dark:bg-amber-950/20">
                            <div className="text-[11px] text-amber-700 dark:text-amber-300">
                                {t('accounts.supplier.stat_unuploaded', '未上台子 (待上传)')}
                            </div>
                            <div className="text-xl font-bold text-amber-700 dark:text-amber-300 font-mono mt-0.5">
                                {preStats.unuploaded}
                            </div>
                        </div>
                    </div>

                    {/* Tab 1: Batch Upload */}
                    {activeTab === 'upload' && (
                        <div className="space-y-4">
                            <div className="p-4 rounded-xl border border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 flex flex-col md:flex-row md:items-center justify-between gap-4">
                                <div className="space-y-2">
                                    <label className="flex items-center gap-2 text-xs text-gray-700 dark:text-gray-200 cursor-pointer select-none">
                                        <input
                                            type="checkbox"
                                            checked={onlyUnuploaded}
                                            disabled={isRunning}
                                            onChange={(e) => setOnlyUnuploaded(e.target.checked)}
                                            className="rounded border-gray-300 text-blue-600 focus:ring-blue-500"
                                        />
                                        <span className="font-medium">
                                            {t(
                                                'accounts.supplier.only_unuploaded',
                                                '仅上传未上台子的账号（上传前自动核对台子最新列表）'
                                            )}
                                        </span>
                                    </label>
                                    <label className="flex items-center gap-2 text-xs text-gray-600 dark:text-gray-300 cursor-pointer select-none">
                                        <input
                                            type="checkbox"
                                            checked={skipIneligible}
                                            disabled={isRunning}
                                            onChange={(e) => setSkipIneligible(e.target.checked)}
                                            className="rounded border-gray-300 text-blue-600 focus:ring-blue-500"
                                        />
                                        <span>
                                            {t(
                                                'accounts.supplier.skip_ineligible',
                                                '自动跳过已确认为“无反重力登录权限”的账号'
                                            )}
                                        </span>
                                    </label>
                                    <label className="flex items-center gap-2 text-xs text-gray-600 dark:text-gray-300 cursor-pointer select-none">
                                        <input
                                            type="checkbox"
                                            checked={checkAccessBeforeUpload}
                                            disabled={isRunning}
                                            onChange={(e) => setCheckAccessBeforeUpload(e.target.checked)}
                                            className="rounded border-gray-300 text-blue-600 focus:ring-blue-500"
                                        />
                                        <span>
                                            {t(
                                                'accounts.supplier.check_access_before_upload',
                                                '上号前先自动对待上传账号执行反重力登录权限检测'
                                            )}
                                        </span>
                                    </label>
                                    <label className="flex items-center gap-2 text-xs text-gray-600 dark:text-gray-300 cursor-pointer select-none">
                                        <input
                                            type="checkbox"
                                            checked={skipAbnormal}
                                            disabled={isRunning}
                                            onChange={(e) => setSkipAbnormal(e.target.checked)}
                                            className="rounded border-gray-300 text-blue-600 focus:ring-blue-500"
                                        />
                                        <span>
                                            {t(
                                                'accounts.supplier.skip_abnormal',
                                                '跳过本地异常 / 封禁 / 403 锁定的账号'
                                            )}
                                        </span>
                                    </label>
                                </div>

                                <button
                                    type="button"
                                    disabled={isRunning || targetAccounts.length === 0}
                                    onClick={() => handleStartBatchUpload()}
                                    className="px-4 py-2.5 rounded-xl bg-blue-600 hover:bg-blue-700 text-white text-xs font-semibold flex items-center justify-center gap-2 shadow-xs transition-all disabled:opacity-50 shrink-0"
                                >
                                    {isRunning ? (
                                        <>
                                            <RefreshCw className="w-4 h-4 animate-spin" />
                                            <span>{t('accounts.supplier.uploading', '正在批量上号...')}</span>
                                        </>
                                    ) : (
                                        <>
                                            <Upload className="w-4 h-4" />
                                            <span>
                                                {t('accounts.supplier.start_upload', '开始批量上号')}
                                                {` (${onlyUnuploaded ? preStats.pendingUpload : targetAccounts.length})`}
                                            </span>
                                        </>
                                    )}
                                </button>
                            </div>

                            {/* Live Streaming Progress */}
                            {isRunning && (
                                <div className="p-3.5 rounded-xl border border-blue-200 dark:border-blue-800/50 bg-blue-50/50 dark:bg-blue-950/25 space-y-2">
                                    <div className="flex items-center justify-between text-xs">
                                        <span className="font-medium text-blue-700 dark:text-blue-300">
                                            {progress?.phase === 'checking'
                                                ? '正在预同步台子在线账号列表...'
                                                : progress?.current_email
                                                    ? `正在上传: ${progress.current_email}`
                                                    : t('accounts.supplier.uploading', '正在批量上号...')}
                                        </span>
                                        {progress && progress.total > 0 && (
                                            <span className="font-mono font-semibold text-blue-700 dark:text-blue-300">
                                                {progress.current} / {progress.total}
                                            </span>
                                        )}
                                    </div>
                                    <div className="w-full h-2 rounded-full bg-blue-100 dark:bg-blue-900/40 overflow-hidden">
                                        <div
                                            className="h-2 rounded-full bg-blue-600 transition-all duration-300"
                                            style={{
                                                width:
                                                    progress && progress.total > 0
                                                        ? `${Math.min(100, Math.round((progress.current / progress.total) * 100))}%`
                                                        : '35%',
                                            }}
                                        />
                                    </div>
                                </div>
                            )}

                            {/* Upload Result Table */}
                            {uploadResult && (
                                <div className="space-y-3">
                                    <div className="flex flex-wrap items-center justify-between gap-2">
                                        <div className="flex flex-wrap items-center gap-1.5 text-xs">
                                            <button
                                                type="button"
                                                onClick={() => setUploadFilter('all')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    uploadFilter === 'all'
                                                        ? 'bg-blue-600 text-white border-blue-600'
                                                        : 'bg-white dark:bg-base-100 text-gray-600 dark:text-gray-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                全部 ({uploadResult.items.length})
                                            </button>
                                            <button
                                                type="button"
                                                onClick={() => setUploadFilter('success')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    uploadFilter === 'success'
                                                        ? 'bg-emerald-600 text-white border-emerald-600'
                                                        : 'bg-white dark:bg-base-100 text-emerald-700 dark:text-emerald-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                新增/更新 ({uploadResult.created + uploadResult.updated})
                                            </button>
                                            <button
                                                type="button"
                                                onClick={() => setUploadFilter('already')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    uploadFilter === 'already'
                                                        ? 'bg-cyan-600 text-white border-cyan-600'
                                                        : 'bg-white dark:bg-base-100 text-cyan-700 dark:text-cyan-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                已上台/跳过 ({uploadResult.already_uploaded_skipped + uploadResult.skipped})
                                            </button>
                                            <button
                                                type="button"
                                                onClick={() => setUploadFilter('failed')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    uploadFilter === 'failed'
                                                        ? 'bg-rose-600 text-white border-rose-600'
                                                        : 'bg-white dark:bg-base-100 text-rose-700 dark:text-rose-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                失败 ({uploadResult.failed})
                                            </button>
                                        </div>

                                        <div className="relative w-52">
                                            <Search className="w-3.5 h-3.5 text-gray-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
                                            <input
                                                type="text"
                                                value={resultSearch}
                                                onChange={(e) => setResultSearch(e.target.value)}
                                                placeholder="搜索邮箱 / 台子ID..."
                                                className="w-full pl-8 pr-3 py-1 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-1 focus:ring-blue-500"
                                            />
                                        </div>
                                    </div>

                                    <div className="rounded-xl border border-gray-200 dark:border-base-300 overflow-hidden max-h-72 overflow-y-auto">
                                        <table className="w-full text-left text-xs">
                                            <thead className="bg-gray-50 dark:bg-base-200 text-gray-600 dark:text-gray-300 sticky top-0 z-10">
                                                <tr>
                                                    <th className="px-3 py-2 font-semibold">账号邮箱</th>
                                                    <th className="px-3 py-2 font-semibold">上号结果</th>
                                                    <th className="px-3 py-2 font-semibold">台子 ID / 套餐</th>
                                                    <th className="px-3 py-2 font-semibold">详情 / 提示</th>
                                                    <th className="px-3 py-2 font-semibold text-right">操作</th>
                                                </tr>
                                            </thead>
                                            <tbody className="divide-y divide-gray-100 dark:divide-base-200 bg-white dark:bg-base-100">
                                                {filteredUploadItems.map((item) => {
                                                    const snap = usageSnapshots[item.local_account_id];
                                                    return (
                                                        <tr key={item.local_account_id} className="hover:bg-gray-50/80 dark:hover:bg-base-200/50">
                                                            <td className="px-3 py-2 font-medium text-gray-900 dark:text-base-content truncate max-w-[200px]" title={item.email}>
                                                                {item.email}
                                                            </td>
                                                            <td className="px-3 py-2 whitespace-nowrap">
                                                                {renderUploadStatusBadge(item.result)}
                                                            </td>
                                                            <td className="px-3 py-2 font-mono text-[11px] text-gray-600 dark:text-gray-300">
                                                                {item.supplier_account_id ? (
                                                                    <div className="flex items-center gap-1.5">
                                                                        <span>{item.supplier_account_id}</span>
                                                                        <button
                                                                            type="button"
                                                                            onClick={() => {
                                                                                void copyToClipboard(item.supplier_account_id!);
                                                                                showToast('已复制台子账号 ID', 'success');
                                                                            }}
                                                                            className="text-gray-400 hover:text-blue-600"
                                                                            title="复制台子账号 ID"
                                                                        >
                                                                            <Copy className="w-3 h-3" />
                                                                        </button>
                                                                        {item.tier_id && (
                                                                            <span className="px-1.5 py-0.5 rounded bg-gray-100 dark:bg-base-200 text-[10px]">
                                                                                {item.tier_id}
                                                                            </span>
                                                                        )}
                                                                    </div>
                                                                ) : (
                                                                    <span className="text-gray-400">-</span>
                                                                )}
                                                            </td>
                                                            <td className="px-3 py-2 text-[11px] max-w-[220px]">
                                                                {item.error ? (
                                                                    <span className="text-rose-600 dark:text-rose-400 break-all">{item.error}</span>
                                                                ) : snap ? (
                                                                    <span className="text-cyan-700 dark:text-cyan-300 font-mono">
                                                                        24h请求: {snap.requests_24h ?? 0} · 错误: {snap.errors_24h ?? 0}
                                                                    </span>
                                                                ) : item.warnings && item.warnings.length > 0 ? (
                                                                    <span className="text-amber-600 dark:text-amber-400">{item.warnings.join('; ')}</span>
                                                                ) : (
                                                                    <span className="text-gray-400">{item.status || '正常'}</span>
                                                                )}
                                                            </td>
                                                            <td className="px-3 py-2 text-right whitespace-nowrap">
                                                                {item.supplier_account_id && (
                                                                    <button
                                                                        type="button"
                                                                        disabled={probingUsageId === item.local_account_id}
                                                                        onClick={() => handleProbeSingleUsage(item.local_account_id)}
                                                                        className="px-2 py-1 rounded-md border border-gray-200 dark:border-base-300 hover:border-cyan-400 text-[11px] font-medium text-gray-700 dark:text-gray-200 inline-flex items-center gap-1"
                                                                    >
                                                                        <Activity className={cn('w-3 h-3 text-cyan-600', probingUsageId === item.local_account_id && 'animate-spin')} />
                                                                        <span>{t('accounts.supplier.query_24h_usage', '查 24h 用量')}</span>
                                                                    </button>
                                                                )}
                                                            </td>
                                                        </tr>
                                                    );
                                                })}
                                            </tbody>
                                        </table>
                                    </div>
                                </div>
                            )}
                        </div>
                    )}

                    {/* Tab 2: Batch Check Upload Status */}
                    {activeTab === 'check' && (
                        <div className="space-y-4">
                            <div className="p-4 rounded-xl border border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 flex flex-col md:flex-row md:items-center justify-between gap-4">
                                <div className="space-y-1.5">
                                    <label className="flex items-center gap-2 text-xs text-gray-700 dark:text-gray-200 cursor-pointer select-none">
                                        <input
                                            type="checkbox"
                                            checked={verifyUsage}
                                            disabled={isRunning}
                                            onChange={(e) => setVerifyUsage(e.target.checked)}
                                            className="rounded border-gray-300 text-cyan-600 focus:ring-cyan-500"
                                        />
                                        <span className="font-medium">
                                            {t(
                                                'accounts.supplier.verify_usage',
                                                '同时调用单账号 24h 用量接口 (/accounts/ID/usage?range=24h) 深度核验'
                                            )}
                                        </span>
                                    </label>
                                    <p className="text-[11px] text-gray-500 dark:text-gray-400 pl-5">
                                        默认通过台子账号列表快速比对全部账号并同步状态，您也可在结果列表中对任意单账号点击“查 24h 用量”实时查询。
                                    </p>
                                </div>

                                <div className="flex items-center gap-2 shrink-0">
                                    {checkResult && checkResult.unuploaded_count > 0 && !isRunning && (
                                        <button
                                            type="button"
                                            onClick={() => {
                                                const missingIds = checkResult.items
                                                    .filter((i) => !i.uploaded)
                                                    .map((i) => i.local_account_id);
                                                setActiveTab('upload');
                                                void handleStartBatchUpload(missingIds);
                                            }}
                                            className="px-3 py-2.5 rounded-xl border border-blue-300 dark:border-blue-700 bg-blue-50 dark:bg-blue-950/30 hover:bg-blue-100 text-blue-700 dark:text-blue-300 text-xs font-semibold flex items-center gap-1.5 transition-colors"
                                        >
                                            <Upload className="w-3.5 h-3.5" />
                                            <span>一键上传未上台 ({checkResult.unuploaded_count})</span>
                                        </button>
                                    )}

                                    <button
                                        type="button"
                                        disabled={isRunning || targetAccounts.length === 0}
                                        onClick={handleStartCheck}
                                        className="px-4 py-2.5 rounded-xl bg-cyan-600 hover:bg-cyan-700 text-white text-xs font-semibold flex items-center justify-center gap-2 shadow-xs transition-all disabled:opacity-50"
                                    >
                                        {isRunning ? (
                                            <>
                                                <RefreshCw className="w-4 h-4 animate-spin" />
                                                <span>{t('accounts.supplier.checking', '正在检测上号情况...')}</span>
                                            </>
                                        ) : (
                                            <>
                                                <ListChecks className="w-4 h-4" />
                                                <span>
                                                    {t('accounts.supplier.start_check', '立即检测上号情况')} ({targetAccounts.length})
                                                </span>
                                            </>
                                        )}
                                    </button>
                                </div>
                            </div>

                            {checkResult && (
                                <div className="space-y-3">
                                    <div className="flex flex-wrap items-center justify-between gap-2">
                                        <div className="flex flex-wrap items-center gap-1.5 text-xs">
                                            <button
                                                type="button"
                                                onClick={() => setCheckFilter('all')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    checkFilter === 'all'
                                                        ? 'bg-cyan-600 text-white border-cyan-600'
                                                        : 'bg-white dark:bg-base-100 text-gray-600 dark:text-gray-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                全部 ({checkResult.total_checked})
                                            </button>
                                            <button
                                                type="button"
                                                onClick={() => setCheckFilter('uploaded')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    checkFilter === 'uploaded'
                                                        ? 'bg-emerald-600 text-white border-emerald-600'
                                                        : 'bg-white dark:bg-base-100 text-emerald-700 dark:text-emerald-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                已上台 ({checkResult.uploaded_count})
                                            </button>
                                            <button
                                                type="button"
                                                onClick={() => setCheckFilter('unuploaded')}
                                                className={cn(
                                                    'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                    checkFilter === 'unuploaded'
                                                        ? 'bg-amber-600 text-white border-amber-600'
                                                        : 'bg-white dark:bg-base-100 text-amber-700 dark:text-amber-300 border-gray-200 dark:border-base-300'
                                                )}
                                            >
                                                未上台 ({checkResult.unuploaded_count})
                                            </button>
                                            {checkResult.abnormal_count > 0 && (
                                                <button
                                                    type="button"
                                                    onClick={() => setCheckFilter('abnormal')}
                                                    className={cn(
                                                        'px-2.5 py-1 rounded-lg font-medium border transition-colors',
                                                        checkFilter === 'abnormal'
                                                            ? 'bg-rose-600 text-white border-rose-600'
                                                            : 'bg-white dark:bg-base-100 text-rose-700 dark:text-rose-300 border-gray-200 dark:border-base-300'
                                                    )}
                                                >
                                                    台子状态异常 ({checkResult.abnormal_count})
                                                </button>
                                            )}
                                            {checkResult.remote_total > 0 && (
                                                <span className="text-[11px] text-gray-500 dark:text-gray-400 ml-1">
                                                    台子远端总账号: <strong className="font-mono">{checkResult.remote_total}</strong>
                                                </span>
                                            )}
                                        </div>

                                        <div className="relative w-52">
                                            <Search className="w-3.5 h-3.5 text-gray-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
                                            <input
                                                type="text"
                                                value={resultSearch}
                                                onChange={(e) => setResultSearch(e.target.value)}
                                                placeholder="搜索邮箱 / 台子ID..."
                                                className="w-full pl-8 pr-3 py-1 rounded-lg text-xs bg-white dark:bg-base-100 text-gray-900 dark:text-base-content border border-gray-200 dark:border-base-300 focus:outline-none focus:ring-1 focus:ring-cyan-500"
                                            />
                                        </div>
                                    </div>

                                    <div className="rounded-xl border border-gray-200 dark:border-base-300 overflow-hidden max-h-72 overflow-y-auto">
                                        <table className="w-full text-left text-xs">
                                            <thead className="bg-gray-50 dark:bg-base-200 text-gray-600 dark:text-gray-300 sticky top-0 z-10">
                                                <tr>
                                                    <th className="px-3 py-2 font-semibold">账号邮箱</th>
                                                    <th className="px-3 py-2 font-semibold">上台状态</th>
                                                    <th className="px-3 py-2 font-semibold">台子 ID / 套餐</th>
                                                    <th className="px-3 py-2 font-semibold">24h 用量 (请求/错误/限流)</th>
                                                    <th className="px-3 py-2 font-semibold text-right">单账号核验</th>
                                                </tr>
                                            </thead>
                                            <tbody className="divide-y divide-gray-100 dark:divide-base-200 bg-white dark:bg-base-100">
                                                {filteredCheckItems.map((item) => {
                                                    const snap = usageSnapshots[item.local_account_id];
                                                    const req24 = snap?.requests_24h ?? item.requests_24h;
                                                    const err24 = snap?.errors_24h ?? item.errors_24h;
                                                    const rl24 = snap?.rate_limited_24h ?? item.rate_limited_24h;
                                                    const isAbnormalRemote =
                                                        item.uploaded &&
                                                        (item.disabled === true ||
                                                            item.schedulable === false ||
                                                            Boolean(
                                                                item.status &&
                                                                    !['active', 'ok', 'healthy', 'ready'].includes(
                                                                        item.status.toLowerCase()
                                                                    )
                                                            ));

                                                    return (
                                                        <tr key={item.local_account_id} className="hover:bg-gray-50/80 dark:hover:bg-base-200/50">
                                                            <td className="px-3 py-2 font-medium text-gray-900 dark:text-base-content truncate max-w-[200px]" title={item.email}>
                                                                {item.email}
                                                            </td>
                                                            <td className="px-3 py-2 whitespace-nowrap">
                                                                {item.uploaded ? (
                                                                    <span
                                                                        className={cn(
                                                                            'inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold border',
                                                                            isAbnormalRemote
                                                                                ? 'bg-amber-50 text-amber-700 border-amber-200/80 dark:bg-amber-950/40 dark:text-amber-300 dark:border-amber-800/50'
                                                                                : 'bg-emerald-50 text-emerald-700 border-emerald-200/80 dark:bg-emerald-950/40 dark:text-emerald-300 dark:border-emerald-800/50'
                                                                        )}
                                                                    >
                                                                        {isAbnormalRemote ? (
                                                                            <AlertTriangle className="w-3 h-3" />
                                                                        ) : (
                                                                            <CheckCircle2 className="w-3 h-3" />
                                                                        )}
                                                                        <span>
                                                                            已上台{item.status ? ` · ${item.status}` : ''}
                                                                        </span>
                                                                    </span>
                                                                ) : (
                                                                    <span className="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] font-semibold bg-gray-100 text-gray-600 border border-gray-200 dark:bg-white/10 dark:text-gray-400 dark:border-white/10">
                                                                        未上台
                                                                    </span>
                                                                )}
                                                            </td>
                                                            <td className="px-3 py-2 font-mono text-[11px] text-gray-600 dark:text-gray-300">
                                                                {item.supplier_account_id ? (
                                                                    <div className="flex items-center gap-1.5">
                                                                        <span>{item.supplier_account_id}</span>
                                                                        <button
                                                                            type="button"
                                                                            onClick={() => {
                                                                                void copyToClipboard(item.supplier_account_id!);
                                                                                showToast('已复制台子账号 ID', 'success');
                                                                            }}
                                                                            className="text-gray-400 hover:text-cyan-600"
                                                                            title="复制台子账号 ID"
                                                                        >
                                                                            <Copy className="w-3 h-3" />
                                                                        </button>
                                                                        {item.tier_id && (
                                                                            <span className="px-1.5 py-0.5 rounded bg-gray-100 dark:bg-base-200 text-[10px]">
                                                                                {item.tier_id}
                                                                            </span>
                                                                        )}
                                                                    </div>
                                                                ) : (
                                                                    <span className="text-gray-400">-</span>
                                                                )}
                                                            </td>
                                                            <td className="px-3 py-2 font-mono text-[11px]">
                                                                {item.uploaded &&
                                                                (req24 !== undefined || err24 !== undefined || rl24 !== undefined) ? (
                                                                    <span className="text-gray-700 dark:text-gray-200">
                                                                        {req24 ?? 0} /{' '}
                                                                        <span className={cn((err24 ?? 0) > 0 && 'text-rose-600 font-bold')}>
                                                                            {err24 ?? 0}
                                                                        </span>{' '}
                                                                        /{' '}
                                                                        <span className={cn((rl24 ?? 0) > 0 && 'text-amber-600 font-bold')}>
                                                                            {rl24 ?? 0}
                                                                        </span>
                                                                    </span>
                                                                ) : item.error ? (
                                                                    <span className="text-rose-600 dark:text-rose-400">{item.error}</span>
                                                                ) : (
                                                                    <span className="text-gray-400">-</span>
                                                                )}
                                                            </td>
                                                            <td className="px-3 py-2 text-right whitespace-nowrap">
                                                                {item.uploaded && item.supplier_account_id && (
                                                                    <button
                                                                        type="button"
                                                                        disabled={probingUsageId === item.local_account_id}
                                                                        onClick={() => handleProbeSingleUsage(item.local_account_id)}
                                                                        className="px-2 py-1 rounded-md border border-gray-200 dark:border-base-300 hover:border-cyan-400 text-[11px] font-medium text-gray-700 dark:text-gray-200 inline-flex items-center gap-1"
                                                                    >
                                                                        <Activity className={cn('w-3 h-3 text-cyan-600', probingUsageId === item.local_account_id && 'animate-spin')} />
                                                                        <span>{t('accounts.supplier.query_24h_usage', '查 24h 用量')}</span>
                                                                    </button>
                                                                )}
                                                            </td>
                                                        </tr>
                                                    );
                                                })}
                                            </tbody>
                                        </table>
                                    </div>
                                </div>
                            )}
                        </div>
                    )}
                </div>
            </div>
        </div>
    );
}

export default SupplierModal;
