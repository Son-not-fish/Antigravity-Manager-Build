import { useEffect, useState } from 'react';
import {
    Activity,
    CheckCircle2,
    Eye,
    EyeOff,
    Globe,
    KeyRound,
    RefreshCw,
    RotateCcw,
    Save,
} from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
    getSupplierConfig,
    saveSupplierConfig,
    testSupplierConnection,
} from '../../services/accountService';
import { DEFAULT_SUPPLIER_BASE_URL } from '../../types/account';
import { showToast } from '../common/ToastContainer';

export function SupplierConfigCard() {
    const { t } = useTranslation();

    const [baseUrl, setBaseUrl] = useState(DEFAULT_SUPPLIER_BASE_URL);
    const [apiKey, setApiKey] = useState('');
    const [onConflict, setOnConflict] = useState<'update' | 'skip'>('update');
    const [showKey, setShowKey] = useState(false);

    const [isSaving, setIsSaving] = useState(false);
    const [isTesting, setIsTesting] = useState(false);
    const [lastTestMsg, setLastTestMsg] = useState<string | null>(null);

    useEffect(() => {
        let cancelled = false;
        getSupplierConfig()
            .then((cfg) => {
                if (cancelled || !cfg) return;
                setBaseUrl((cfg.base_url || DEFAULT_SUPPLIER_BASE_URL).trim());
                setApiKey((cfg.api_key || '').trim());
                setOnConflict(cfg.on_conflict === 'skip' ? 'skip' : 'update');
            })
            .catch(() => {});
        return () => {
            cancelled = true;
        };
    }, []);

    const handleSave = async () => {
        if (isSaving) return;
        const cleanUrl = (baseUrl || DEFAULT_SUPPLIER_BASE_URL).trim();
        setIsSaving(true);
        try {
            const saved = await saveSupplierConfig({
                base_url: cleanUrl,
                api_key: apiKey.trim(),
                on_conflict: onConflict,
            });
            setBaseUrl((saved.base_url || cleanUrl).trim());
            setApiKey((saved.api_key || '').trim());
            setOnConflict(saved.on_conflict === 'skip' ? 'skip' : 'update');
            showToast(t('accounts.supplier.config_saved', '台子接口配置已保存'), 'success');
        } catch (err) {
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsSaving(false);
        }
    };

    const handleTest = async () => {
        if (isTesting) return;
        const cleanKey = apiKey.trim();
        if (!cleanKey) {
            showToast(
                t('accounts.supplier.config_missing_key', '请先填写台子接口认证令牌 (yfp_...)'),
                'warning'
            );
            return;
        }
        setIsTesting(true);
        setLastTestMsg(null);
        try {
            const cleanUrl = (baseUrl || DEFAULT_SUPPLIER_BASE_URL).trim();
            const res = await testSupplierConnection({
                base_url: cleanUrl,
                api_key: cleanKey,
                on_conflict: onConflict,
            });
            setLastTestMsg(res.message);
            showToast(res.message, 'success');
        } catch (err) {
            setLastTestMsg(null);
            showToast(`${t('common.error')}: ${err}`, 'error');
        } finally {
            setIsTesting(false);
        }
    };

    return (
        <div className="group bg-white dark:bg-base-100 rounded-xl p-5 border border-gray-100 dark:border-base-200 hover:border-blue-200 transition-all duration-300 shadow-sm">
            <div className="flex flex-wrap items-center justify-between gap-4">
                <div className="flex items-center gap-4">
                    <div className="w-10 h-10 rounded-xl bg-blue-50 dark:bg-blue-900/20 flex items-center justify-center text-blue-600 dark:text-blue-400 group-hover:bg-blue-600 group-hover:text-white transition-all duration-300">
                        <Globe size={20} />
                    </div>
                    <div>
                        <div className="font-bold text-gray-900 dark:text-gray-100">
                            {t('accounts.supplier.config_title', '台子接口配置')}
                        </div>
                        <p className="text-xs text-gray-500 dark:text-gray-400 mt-0.5">
                            配置供号平台（台子）的接口地址与 Bearer / X-Api-Key 认证令牌，用于账号管理中的【批量上号】与【检测上号情况】。
                        </p>
                    </div>
                </div>

                <div className="flex items-center gap-2">
                    <button
                        type="button"
                        disabled={isTesting || isSaving}
                        onClick={handleTest}
                        className="px-3 py-1.5 rounded-lg border border-gray-200 dark:border-base-300 bg-white dark:bg-base-100 hover:bg-gray-50 dark:hover:bg-base-200 text-gray-700 dark:text-gray-200 text-xs font-medium flex items-center gap-1.5 transition-colors disabled:opacity-50"
                    >
                        {isTesting ? (
                            <RefreshCw className="w-3.5 h-3.5 animate-spin text-cyan-600" />
                        ) : (
                            <Activity className="w-3.5 h-3.5 text-cyan-600" />
                        )}
                        <span>测试连接</span>
                    </button>

                    <button
                        type="button"
                        disabled={isSaving || isTesting}
                        onClick={handleSave}
                        className="px-3.5 py-1.5 rounded-lg bg-blue-600 hover:bg-blue-700 text-white text-xs font-medium flex items-center gap-1.5 transition-colors disabled:opacity-50 shadow-2xs"
                    >
                        <Save className="w-3.5 h-3.5" />
                        <span>{t('accounts.supplier.save_config', '保存配置')}</span>
                    </button>
                </div>
            </div>

            <div className="mt-4 pt-4 border-t border-gray-50 dark:border-base-300 grid grid-cols-1 md:grid-cols-12 gap-3">
                <div className="md:col-span-5">
                    <div className="flex items-center justify-between mb-1">
                        <label className="text-xs font-semibold text-gray-700 dark:text-gray-300">
                            {t('accounts.supplier.base_url', '接口地址')}
                        </label>
                        {baseUrl.trim() !== DEFAULT_SUPPLIER_BASE_URL && (
                            <button
                                type="button"
                                onClick={() => setBaseUrl(DEFAULT_SUPPLIER_BASE_URL)}
                                className="text-[11px] text-blue-600 dark:text-blue-400 hover:underline inline-flex items-center gap-0.5"
                            >
                                <RotateCcw className="w-3 h-3" />
                                <span>恢复默认地址</span>
                            </button>
                        )}
                    </div>
                    <input
                        type="text"
                        value={baseUrl}
                        onChange={(e) => setBaseUrl(e.target.value)}
                        placeholder={DEFAULT_SUPPLIER_BASE_URL}
                        className="w-full px-3 py-2 bg-gray-50 dark:bg-base-200 border border-gray-200 dark:border-base-300 rounded-lg focus:ring-2 focus:ring-blue-500 outline-none text-xs font-mono text-gray-900 dark:text-gray-100"
                    />
                </div>

                <div className="md:col-span-5">
                    <label className="block text-xs font-semibold text-gray-700 dark:text-gray-300 mb-1">
                        {t('accounts.supplier.api_key', '认证令牌 (Bearer / X-Api-Key)')}
                    </label>
                    <div className="relative">
                        <KeyRound className="w-3.5 h-3.5 text-gray-400 absolute left-2.5 top-1/2 -translate-y-1/2" />
                        <input
                            type={showKey ? 'text' : 'password'}
                            value={apiKey}
                            onChange={(e) => setApiKey(e.target.value)}
                            placeholder={t(
                                'accounts.supplier.api_key_placeholder',
                                '输入 yfp_... 令牌（支持直接粘贴 Bearer yfp_...）'
                            )}
                            className="w-full pl-8 pr-8 py-2 bg-gray-50 dark:bg-base-200 border border-gray-200 dark:border-base-300 rounded-lg focus:ring-2 focus:ring-blue-500 outline-none text-xs font-mono text-gray-900 dark:text-gray-100"
                        />
                        <button
                            type="button"
                            onClick={() => setShowKey((v) => !v)}
                            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-gray-400 hover:text-gray-600 dark:hover:text-gray-200"
                        >
                            {showKey ? <EyeOff className="w-3.5 h-3.5" /> : <Eye className="w-3.5 h-3.5" />}
                        </button>
                    </div>
                </div>

                <div className="md:col-span-2">
                    <label className="block text-xs font-semibold text-gray-700 dark:text-gray-300 mb-1">
                        {t('accounts.supplier.on_conflict', '冲突策略')}
                    </label>
                    <select
                        value={onConflict}
                        onChange={(e) => setOnConflict(e.target.value === 'skip' ? 'skip' : 'update')}
                        className="w-full px-2.5 py-2 bg-gray-50 dark:bg-base-200 border border-gray-200 dark:border-base-300 rounded-lg focus:ring-2 focus:ring-blue-500 outline-none text-xs text-gray-900 dark:text-gray-100"
                    >
                        <option value="update">{t('accounts.supplier.conflict_update', '覆盖更新 (update)')}</option>
                        <option value="skip">{t('accounts.supplier.conflict_skip', '跳过已存在 (skip)')}</option>
                    </select>
                </div>
            </div>

            {lastTestMsg && (
                <div className="mt-3 flex items-center gap-1.5 text-xs text-emerald-700 dark:text-emerald-300">
                    <CheckCircle2 className="w-3.5 h-3.5 shrink-0" />
                    <span>{lastTestMsg}</span>
                </div>
            )}
        </div>
    );
}

export default SupplierConfigCard;
