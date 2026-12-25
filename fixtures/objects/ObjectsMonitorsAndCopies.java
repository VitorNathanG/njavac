interface MonitorMarker {
}

class PlainMonitor implements MonitorMarker {
}

class CopiedValue implements Cloneable {
    int value = 1;

    public Object clone() throws CloneNotSupportedException {
        System.out.println("CopiedValue.clone " + value);
        return super.clone();
    }
}

class NarrowCopy extends CopiedValue {
    public NarrowCopy clone() throws CloneNotSupportedException {
        System.out.println("NarrowCopy.clone " + value);
        NarrowCopy copy = (NarrowCopy) super.clone();
        copy.value++;
        return copy;
    }
}

class ArrayCopy implements Cloneable {
    protected int[] clone() {
        return new int[] {4, 5};
    }

    static Object copyOf(ArrayCopy fixed) {
        return fixed.clone();
    }
}

public class ObjectsMonitorsAndCopies {
    static void wake(MonitorMarker marker) {
        synchronized (marker) {
            marker.notify();
            marker.notifyAll();
        }
        System.out.println("woke a marker");
    }

    static void wakeArray(int[] array) {
        synchronized (array) {
            array.notify();
            array.notifyAll();
        }
        System.out.println("woke an array");
    }

    static void wakePlain(PlainMonitor plain) {
        synchronized (plain) {
            plain.notifyAll();
        }
        try {
            plain.notify();
            System.out.println("not reached");
        } catch (IllegalMonitorStateException e) {
            System.out.println("no monitor");
        }
    }

    static void await(Object lock) throws InterruptedException {
        synchronized (lock) {
            lock.wait(1L);
        }
        System.out.println("waited");
    }

    public static void main(String[] args) throws Exception {
        PlainMonitor plain = new PlainMonitor();
        wake(plain);
        wakeArray(new int[1]);
        wakePlain(plain);
        await(plain);
        NarrowCopy narrow = new NarrowCopy();
        System.out.println(narrow.clone().value);
        CopiedValue copied = narrow;
        Object copy = copied.clone();
        System.out.println(copy instanceof NarrowCopy);
        System.out.println(((NarrowCopy) copy).value);
        System.out.println(ArrayCopy.copyOf(new ArrayCopy()) instanceof int[]);
        System.out.println(new ArrayCopy().clone()[1]);
    }
}
