// The Tasks screen: work that takes a while, such as reading a whole site or
// downloading a video. app.js calls Tasks.init() once somebody is signed in.
const Tasks = {
	timer: null,

	// What the form offers, and what each one sends.
	starts: {
		crawl: ( form ) => [ "crawl" , { url: form.url , max_pages: form.pages } ],
		browser_crawl: ( form ) => [ "crawl" , { url: form.url , max_pages: form.pages , crawler: "crawlee" } ],
		copy: ( form ) => [ "crawl" , { url: form.url , copy: true } ],
		video: ( form ) => [ "download" , { url: form.url , want: "video" } ],
		audio: ( form ) => [ "download" , { url: form.url , want: "audio" } ],
		words: ( form ) => [ "download" , { url: form.url , want: "words" } ],
		file: ( form ) => [ "download" , { url: form.url } ],
		page: ( form ) => [ "page" , { url: form.url } ],
		ai: ( form ) => [ "ai" , { task: form.task , driver: form.driver , ...( form.url ? { url: form.url } : {} ) } ],
	},

	async init() {
		const kind = Dom.get( "tasks-kind" );
		Object.keys( this.starts ).forEach( ( name ) => kind.append( Dom.el( "option" , { text: I18n.get( `tasks.kind_${name}` ) , attrs: { value: name } } ) ) );
		kind.addEventListener( "change" , () => this.fields() );
		this.fields();
		Dom.show( Dom.get( "tasks-panel" ) , true );
		Dom.onSubmit( Dom.get( "tasks-form" ) , ( event ) => this.start( event ) );
		await this.refresh();
	},

	fields() {
		const kind = Dom.get( "tasks-kind" ).value;
		const isCrawl = kind === "crawl" || kind === "browser_crawl";
		Dom.show( Dom.get( "tasks-pages-field" ) , isCrawl );
		Dom.show( Dom.get( "tasks-ai-field" ) , kind === "ai" );
		Dom.get( "tasks-task" ).required = kind === "ai";
		Dom.get( "tasks-pages" ).required = isCrawl;
		Dom.get( "tasks-url" ).required = kind !== "ai";
		Dom.text( Dom.get( "tasks-url-label" ) , I18n.get( kind === "ai" ? "tasks.url_optional" : "reader.url_label" ) );
	},

	async start( event ) {
		event.preventDefault();
		const [ path , body ] = this.starts[ Dom.get( "tasks-kind" ).value ]( {
			url: Dom.get( "tasks-url" ).value.trim(),
			pages: Number( Dom.get( "tasks-pages" ).value ),
			task: Dom.get( "tasks-task" ).value.trim(),
			driver: Dom.get( "tasks-driver" ).value,
		} );
		await Api.post( `/api/tasks/${path}` , body );
		await this.refresh();
	},

	// Asks again by itself while something is going on.
	async refresh() {
		clearTimeout( this.timer );
		const { tasks } = await Api.request( "/api/tasks" );
		const list = Dom.get( "tasks-list" );
		const open = tasks.some( ( task ) => this.isOpen( task ) );
		// A list that is the same stays, so a text being read or copied does not jump.
		const now = JSON.stringify( tasks );
		if ( now !== this.shown ) {
			this.shown = now;
			const opened = new Set( Array.from( list.querySelectorAll( "details[open]" ) , ( one ) => one.dataset.task ) );
			Dom.clear( list );
			tasks.forEach( ( task ) => list.append( this.row( task , opened.has( task.id ) ) ) );
		}
		Dom.show( Dom.get( "tasks-empty" ) , tasks.length === 0 );
		if ( open ) this.timer = setTimeout( () => this.refresh().catch( () => {} ) , 3000 );
	},

	isOpen( task ) {
		return task.state === "waiting" || task.state === "running";
	},

	row( task , isOpened ) {
		const tones = { done: "success" , failed: "danger" , running: "primary" };
		const facts = [ I18n.get( `tasks.made_${task.kind}` ) , Dom.ago( new Date( task.started_at ) ) ];
		if ( this.isOpen( task ) && task.done ) facts.push( task.total ? `${task.done} / ${task.total}` : String( task.done ) );
		const children = [
			Dom.el( "div" , { class: "d-flex justify-content-between align-items-start gap-2" , children: [
				Dom.el( "span" , { class: "text-break" , text: task.about } ),
				Dom.badge( I18n.get( `tasks.state_${task.state}` ) , tones[ task.state ] || "secondary" ),
			] } ),
			Dom.el( "div" , { class: "small text-body-secondary" , text: facts.join( " · " ) } ),
		];
		if ( task.note ) children.push( Dom.el( "div" , { class: "small text-body-secondary text-break" , text: task.note } ) );
		if ( task.error ) children.push( Dom.el( "div" , { class: "small text-danger text-break" , text: task.error } ) );
		task.warnings.forEach( ( text ) => children.push( Dom.el( "div" , { class: "small text-warning-emphasis text-break" , text } ) ) );
		if ( task.text ) {
			const details = Dom.el( "details" , { class: "mt-2" , children: [
				Dom.el( "summary" , { text: I18n.get( "tasks.text_heading" ) } ),
				Dom.el( "div" , { class: "reader-part text-break mt-2" , text: task.text } ),
			] } );
			details.dataset.task = task.id;
			details.open = isOpened;
			children.push( details );
		}
		task.files.forEach( ( file ) => children.push( Dom.el( "div" , { class: "mt-2" , children: [
			Dom.el( "a" , { class: "text-break" , text: `${file.name} (${Dom.size( file.size )})` , attrs: { href: `/api/files/${file.file_id}/download` , download: file.name } } ),
		] } ) ) );
		if ( this.isOpen( task ) ) {
			const stop = Dom.el( "button" , { class: "btn btn-sm btn-outline-danger mt-2" , text: I18n.get( "tasks.stop_button" ) , attrs: { type: "button" } } );
			Dom.onPress( stop , async () => {
				await Api.post( `/api/tasks/${task.id}/stop` , {} );
				await this.refresh();
			} );
			children.push( stop );
		}
		return Dom.el( "li" , { class: "list-group-item" , children } );
	},
};
