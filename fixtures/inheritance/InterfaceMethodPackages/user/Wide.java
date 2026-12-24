package user;

public interface Wide extends base.Open {
    default String all() {
        return name() + ", " + this.name() + ", " + base.Open.super.name();
    }
}
