package members.deep;

import static members.Names.BASE;

public class Names {
    public static final String PREFIX = "p" + BASE;
    public static final int SILENT = 1;
    public static int LOUD = 2;

    static {
        System.out.println("initialized");
    }
}
