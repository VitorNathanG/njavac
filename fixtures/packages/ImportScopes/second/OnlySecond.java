package scopes.second;

import scopes.first.Named;

public class OnlySecond {
    public String from() {
        return " / " + new Partly().from() + new Named().from();
    }

    public int bits() {
        return Integer.value().bits;
    }
}
