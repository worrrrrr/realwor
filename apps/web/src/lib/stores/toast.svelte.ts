export type ToastType = 'info' | 'success' | 'error';

export interface ToastItem {
    id: string;
    message: string;
    type: ToastType;
}

class ToastStore {
    items = $state<ToastItem[]>([]);

    show(message: string, type: ToastType = 'info', duration = 3500) {
        const id = crypto.randomUUID();
        this.items.push({ id, message, type });
        if (duration > 0) {
            setTimeout(() => this.dismiss(id), duration);
        }
        return id;
    }

    success(message: string) {
        return this.show(message, 'success');
    }

    info(message: string) {
        return this.show(message, 'info');
    }

    error(message: string) {
        return this.show(message, 'error', 5000);
    }

    dismiss(id: string) {
        this.items = this.items.filter((t) => t.id !== id);
    }
}

export const toast = new ToastStore();
