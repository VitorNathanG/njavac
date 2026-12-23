class TraceFailedClassCast extends TraceCastBase {
    public static void main(String[] args) {
        TraceCastBase[] values = {new TraceFailedClassCast(), new TraceCastBase()};
        for (int i = 0; i < 2; i++) {
            TraceFailedClassCast value =
                (TraceFailedClassCast) values[i];
            System.out.println(value != null);
        }
    }
}

class TraceCastBase {}
