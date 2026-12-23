public class TraceThroughClasses {
    static int start(TraceTarget target) {
        return target.next(
            1);
    }

    public static void main(String[] args) {
        start(
            new TraceTarget());
    }
}

class TraceTarget {
    int next(int x) {
        return new TraceTargetInner(x)
            .value;
    }
}

class TraceTargetInner {
    int value;

    TraceTargetInner(int x) {
        value = TraceTargetStatic.K
            / (x - 1);
    }
}

class TraceTargetStatic {
    static int K = 1;
}
