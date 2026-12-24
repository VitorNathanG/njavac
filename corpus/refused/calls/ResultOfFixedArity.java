interface First {
    Object m(int... all);
}

interface Second {
    Object m(int... all);
}

interface Third {
    String m(int[] all);
}

public class ResultOfFixedArity {
    interface All extends First, Second, Third {
    }

    static void call(All all) {
        String fixed = all.m(new int[0]);
        String text = all.m(1); // error: NJS0001
    }
}
